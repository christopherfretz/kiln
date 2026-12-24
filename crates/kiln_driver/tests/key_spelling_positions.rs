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

mod key_spelling_rows;
mod scratch;

use std::fmt::Write as _;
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
/// `kiln++ -v`, which says whether the image was used, is a run of its own on
/// the files and arguments of the parse.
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
        // Flagged without need: the class template's `N` has the type `T`, the
        // specialization's `int`. Were a dependent type equal to every type,
        // whether `S<int>` and `S<long>` differ would depend on whether the
        // class template's run came first.
        "template <class T> struct S {
           template <T... N, class X = pw<c<sizeof...(N)>>> void m() { pw<c<sizeof...(N)>> x; }
         };",
        "using t1 = decltype(S<int>().m<1, 2>());",
        "inline void h(S<int> s) { s.m<1, 2>(); }",
        true,
    ),
    // The same defined outside the class: the body names the parameter of
    // the later declaration, which can have another name.
    (
        "template <class T> struct S {
           template <class... U, class X = pw<c<sizeof...(U)>>> void m(U...);
         };
         template <class T> template <class... V, class X>
         void S<T>::m(V...) { pw<c<sizeof...(V)>> x; }",
        "using t1 = decltype(S<int>().m(1, 2));",
        "inline void h(S<int> s) { s.m(1, 2); }",
        false,
    ),
    (
        "template <class T> struct S {
           template <class... U, class X = pw<c<sizeof...(U)>>> S(T, U...);
         };
         template <class T> template <class... U, class X>
         S<T>::S(T, U...) { pw<c<sizeof...(U)>> x; }",
        "using t1 = decltype(S<int>(1, 2, 3));",
        "inline void h() { S<int> s(1, 2, 3); }",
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
/// such a member gets no declaration image and is replayed ("an expression in
/// a type naming a later class member", "a member redeclared in a
/// specialization"); a class that is no template and the function templates
/// are read from the image.
/// `kiln++ -v`, which says whether the image was used, is a run of its own on
/// the files and arguments of the parse.
#[test]
fn a_member_templates_parameter_survives_a_module() {
    let dir = scratch("spelling-members-module");
    let base = ["-std=c++20", TARGET, "-fclang-compat=22", "-fkiln-bmi-image"];
    let cases = MEMBER_USES
        .iter()
        .map(|c| (c, !c.0.starts_with("template")))
        .chain(FREE_USES.iter().map(|c| (c, true)));
    for (&(decls, a, b, real), image) in cases {
        for (unit, user) in [(a.to_owned(), b), (format!("{a}\n{b}"), "")] {
            // An out-of-class definition cannot be exported.
            let (class, outside) = match decls.find("template <class T> template") {
                Some(i) => decls.split_at(i),
                None => (decls, ""),
            };
            let m = format!(
                "export module m;\nexport {{\n{MEMBERS}{class}\n}}\n{outside}\nexport {{\n{unit}\n}}\n"
            );
            std::fs::write(dir.join("m.cppm"), m).unwrap();
            std::fs::write(dir.join("u.cpp"), format!("import m;\n{user}\n")).unwrap();
            let mk = ["-fkiln-written-ref-keys", "--precompile", "m.cppm", "-o", "m.pcm"];
            kiln(&dir, &[&base[..], &mk].concat());
            let v = ["-fkiln-written-ref-keys", "-v", "-fsyntax-only", "-fmodule-file=m=m.pcm"];
            let v = kiln(&dir, &[&base[..], &v, &["u.cpp"]].concat());
            let note = "imported 'm' from its declaration image";
            assert_eq!(v.stderr.contains(note), image, "{decls}: {}", v.stderr);
            let pcm = format!("-fmodule-file=m={}", dir.join("m.pcm").display());
            let user_file = dir.join("u.cpp");
            let args = ["-fsyntax-only", pcm.as_str(), user_file.to_str().unwrap()];
            let r = parse(&[&base[..], &args].concat());
            check_member_uses(&format!("{decls} {unit} | {user}"), "22", &r, real);
        }
    }
}

/// An image from before the comparison by identity (versions 225, 231 and 238)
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
    for old in [225u32, 231, 238] {
        let image = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        image.bytes[..4].copy_from_slice(&old.to_le_bytes());
        std::fs::write(dir.join(format!("old{old}.pcm")), bmi::write(&capsule)).unwrap();
    }
    for (pcm, note) in [
        ("m.pcm", "imported 'm' from its declaration image"),
        ("old225.pcm", "replayed 'm': its declaration image version is 225, expected "),
        ("old231.pcm", "replayed 'm': its declaration image version is 231, expected "),
        ("old238.pcm", "replayed 'm': its declaration image version is 238, expected "),
    ] {
        let import = format!("-fmodule-file=m={pcm}");
        let flags = ["-fkiln-dump-written-ref-spellings", "-fsyntax-only", "-v", &import, "u.cpp"];
        let o = kiln(&dir, &[&base[..], &flags].concat());
        assert!(o.stderr.contains(note), "{pcm}: {}", o.stderr);
        let marked = |l: &str| l.contains("key=alias:pw@") && l.contains(" order-dependent ");
        assert!(o.stdout.lines().any(marked), "{pcm}:\n{}", o.stdout);
    }
}

/// [`HEAD`] with the aliases that drop a constant and a template.
const DROPS: &str = "\
template <class T, int N> using firstn = T;
template <class T, template <class...> class X> using firstx = T;
struct pod { int a; int b; };
template <class T> struct box { T t; };
";

/// One kind of declaration a spelling can name: the kind, one declaration
/// for each of two namespaces (they print alike and are not the same), and
/// the use, with `$` for the template's parameter.
const DECLS: &[(&str, &str, &str, &str)] = &[
    ("typedef", "typedef int t;", "typedef long t;", "bs<first<$, t>>"),
    ("alias", "using t = int;", "using t = long;", "bs<first<$, t *>>"),
    (
        "member typedef",
        "struct M { typedef int t; };",
        "struct M { typedef long t; };",
        "bs<first<$, M::t>>",
    ),
    (
        "member class",
        "struct M { struct c { int i; }; };",
        "struct M { struct c { long i; }; };",
        "bs<firstn<$, sizeof(M::c)>>",
    ),
    ("class", "struct k { int i; };", "struct k { long i; };", "bs<firstn<$, sizeof(k)>>"),
    ("enumeration", "enum k : int { };", "enum k : long { };", "bs<firstn<$, sizeof(k)>>"),
    (
        "class template",
        "template <class T> struct ct { T i; };",
        "template <class T> struct ct { long i; };",
        "bs<first<$, ct<int>>>",
    ),
    (
        "class template of a dependent argument",
        "template <class T> struct ct { T i; };",
        "template <class T> struct ct { long i; };",
        "bs<firstn<$, sizeof(ct<$>)>>",
    ),
    (
        "class template as an argument",
        "template <class T> struct ct { T i; };",
        "template <class T> struct ct { long i; };",
        "bs<firstx<$, ct>>",
    ),
    (
        "alias template",
        "template <class T> using at = T;",
        "template <class T> using at = T *;",
        "bs<first<$, at<$>>>",
    ),
    ("function in sizeof", "int h(int);", "long h(int);", "bs<firstn<$, sizeof(h(0))>>"),
    (
        "function in sizeof, looked up again later",
        "int h(int);",
        "long h(int);",
        "bs<firstn<$, sizeof(h($()))>>",
    ),
    (
        "function in noexcept",
        "void h(int) noexcept;",
        "void h(int);",
        "bs<firstn<$, noexcept(h($()))>>",
    ),
    (
        "function in requires",
        "void h(int);",
        "void h(char *);",
        "bs<firstn<$, requires { h($()); }>>",
    ),
    (
        "class in a type requirement",
        "template <class T> struct M { using t = T; };",
        "template <class T> struct M { using t = T *; };",
        "bs<firstn<$, requires { typename M<$>::t; }>>",
    ),
    (
        "function in a compound requirement",
        "void h(int) noexcept;",
        "void h(int);",
        "bs<firstn<$, requires { { h($()) } noexcept; }>>",
    ),
    (
        "constant in a nested requirement",
        "constexpr int n = 4;",
        "constexpr int n = 8;",
        "bs<firstn<$, requires { requires sizeof($) == n; }>>",
    ),
    ("constant", "constexpr int n = 4;", "constexpr int n = 8;", "bs<firstn<$, n + sizeof($)>>"),
    ("enumerator", "enum { e = 4 };", "enum { e = 8 };", "bs<firstn<$, e + sizeof($)>>"),
    (
        "variable template",
        "template <class T> constexpr int v = 4;",
        "template <class T> constexpr int v = 8;",
        "bs<firstn<$, v<$>>>",
    ),
    (
        "concept",
        "template <class T> concept c = sizeof(T) == 4;",
        "template <class T> concept c = sizeof(T) == 8;",
        "bs<firstn<$, c<$>>>",
    ),
    (
        "member of a dependent offsetof",
        "template <class T> struct M { int m; int k; };",
        "template <class T> struct M { int k; int m; };",
        "bs<firstn<$, __builtin_offsetof(M<$>, m)>>",
    ),
];

/// Declarations that print alike and count as one: nothing is flagged, in the
/// templates' own runs and in those of the two calls.
const ONE_DECL: &[(&str, &str, [&str; 2])] = &[
    (
        "a typedef declared again",
        "typedef int t; template <class A> bs<first<A, t>> f(A &&);
         typedef int t; template <class R> bs<first<R, t>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "a class defined later",
        "struct k; template <class A> bs<first<A, k *>> f(A &&);
         struct k { }; template <class R> bs<first<R, k *>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "a function declared again in a second opening",
        "namespace p { int h(int); template <class A> bs<firstn<A, sizeof(h(A()))>> f(A &&); }
         namespace p { int h(int); template <class R> bs<firstn<R, sizeof(h(R()))>> g(R &&); }",
        ["p::f(0)", "p::g(0)"],
    ),
    (
        "a function declared again by a friend",
        "int h(int); template <class A> bs<firstn<A, sizeof(h(A()))>> f(A &&);
         struct k { friend int h(int); };
         template <class R> bs<firstn<R, sizeof(h(R()))>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "a function declared again with C linkage",
        "extern \"C\" { int h(int); }
         template <class A> bs<firstn<A, sizeof(h(A()))>> f(A &&);
         extern \"C\" int h(int);
         template <class R> bs<firstn<R, sizeof(h(R()))>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "a function declared again, a call that depends on nothing",
        "int h(int); template <class A> bs<firstn<A, sizeof(h(1))>> f(A &&);
         int h(int); template <class R> bs<firstn<R, sizeof(h(1))>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "one overload set, found in another order",
        "namespace y { int h(int); } namespace z { int h(char *); }
         namespace p { using y::h; using z::h;
           template <class A> bs<firstn<A, sizeof(h(A()))>> f(A &&); }
         namespace q { using z::h; using y::h;
           template <class R> bs<firstn<R, sizeof(h(R()))>> g(R &&); }",
        ["", ""],
    ),
    (
        "a variable declared again",
        "extern int v; template <class A> bs<firstn<A, sizeof(v)>> f(A &&);
         extern int v; template <class R> bs<firstn<R, sizeof(v)>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "a static member defined later",
        "struct k { static int m; }; template <class A> bs<firstn<A, sizeof(k::m)>> f(A &&);
         int k::m; template <class R> bs<firstn<R, sizeof(k::m)>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "a namespace opened again",
        "namespace p { typedef int t; } template <class A> bs<first<A, p::t>> f(A &&);
         namespace p { } template <class R> bs<first<R, p::t>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "a member typedef of one type in two instantiations",
        "template <class T> struct S { typedef int t; template <class A> bs<first<A, t>> m(A); };
         template struct S<int>; template struct S<long>;",
        ["S<int>().m(0)", "S<long>().m(0)"],
    ),
    (
        "one typedef through two using-declarations",
        "namespace z { typedef int t; }
         namespace p { using z::t; template <class A> bs<first<A, t>> f(A &&); }
         namespace q { using z::t; template <class A> bs<first<A, t>> f(A &&); }",
        ["p::f(0)", "q::f(0)"],
    ),
    (
        "two typedefs of one name and one type",
        "namespace p { typedef int t; template <class A> bs<first<A, t>> f(A &&); }
         namespace q { typedef int t; template <class A> bs<first<A, t>> f(A &&); }",
        ["p::f(0)", "q::f(0)"],
    ),
    (
        "two member typedefs of one name and one type",
        "struct M { typedef int t; }; struct N { typedef int t; };
         struct p : M { template <class A> bs<first<A, t>> f(A &&); };
         struct q : N { template <class A> bs<first<A, t>> f(A &&); };",
        ["p().f(0)", "q().f(0)"],
    ),
];

/// Declarations that print alike and are two, where no namespace tells them
/// apart.
const TWO_DECLS: &[(&str, &str, [&str; 2])] = &[
    (
        "block-scope typedefs",
        "inline void f() { typedef int t; auto l = []<class A>(A) { return sizeof(bs<first<A, t>>); }; }
         inline void g() { typedef long t; auto l = []<class R>(R) { return sizeof(bs<first<R, t>>); }; }",
        ["", ""],
    ),
    (
        "a member typedef in two instantiations",
        "template <class T> struct S { typedef T t; template <class A> bs<first<A, t>> m(A); };
         template struct S<int>; template struct S<long>;",
        ["S<int>().m(0)", "S<long>().m(0)"],
    ),
    (
        "a member class in two instantiations",
        "template <class T> struct S { struct c { T i; }; template <class A> bs<first<A, c>> m(A); };
         template struct S<int>; template struct S<long>;",
        ["S<int>().m(0)", "S<long>().m(0)"],
    ),
    (
        "a constant parameter of a member template in two instantiations",
        "template <class T, auto N> using firsta = T;
         template <class T> struct S { template <T N, class A> bs<firsta<A, N>> m(A); };
         template struct S<int>; template struct S<long>;",
        ["S<int>().m<1>(0)", "S<long>().m<1>(0)"],
    ),
    (
        "one function through two using-declarations",
        "namespace z { int h(int); }
         namespace p { using z::h; template <class A> bs<firstn<A, sizeof(h(0))>> f(A &&); }
         namespace q { using z::h; template <class A> bs<firstn<A, sizeof(h(0))>> f(A &&); }",
        ["p::f(0)", "q::f(0)"],
    ),
    (
        "two namespace aliases",
        "namespace z { typedef int t; }
         namespace p { namespace y = z; template <class A> bs<first<A, y::t>> f(A &&); }
         namespace q { namespace y = z; template <class A> bs<first<A, y::t>> f(A &&); }",
        ["p::f(0)", "q::f(0)"],
    ),
    (
        "an overload declared between the uses",
        "int h(int); template <class A> bs<firstn<A, sizeof(h(A()))>> f(A &&);
         long h(char *); template <class R> bs<firstn<R, sizeof(h(R()))>> g(R &&);",
        ["", ""],
    ),
    (
        "two function parameters of one name",
        "template <class A> auto f(A &&, int n) -> bs<firstn<A, sizeof(n)>>;
         template <class R> auto g(R &&, long n) -> bs<firstn<R, sizeof(n)>>;",
        ["f(0, 1)", "g(0, 1)"],
    ),
    (
        "a kind without a rule, one text with two values",
        "template <class A> bs<firstn<A, __builtin_LINE()>> f(A &&);
         template <class R> bs<firstn<R, __builtin_LINE()>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "two members in an offsetof, which prints `...`",
        "template <class T> struct M { int m; int k; };
         template <class A> bs<firstn<A, __builtin_offsetof(M<A>, m)>> f(A &&);
         template <class R> bs<firstn<R, __builtin_offsetof(M<R>, k)>> g(R &&);",
        ["f(0)", "g(0)"],
    ),
    (
        "a template template parameter with another default",
        "template <template <class = int> class X, class A> bs<first<A, X<>>> f(A &&, X<A>);
         template <template <class = long> class X, class A> bs<first<A, X<>>> g(A &&, X<A>);",
        ["", ""],
    ),
];

/// A member that only the instantiation finds, of two classes that print
/// alike: the record names the class templates and the members.
const FOUND_LATER: &str = "\
namespace p {
  struct M { typedef int x; };
  template <class T> struct b { typedef M m; };
  template <class A> bs<first<A, typename b<A>::m::x>> f(A);
}
namespace q {
  struct M { typedef long x; };
  template <class T> struct b { typedef M m; };
  template <class A> bs<first<A, typename b<A>::m::x>> f(A);
}
";

/// The two runs of a row of [`DECLS`], with one or with two parameter names.
fn decl_runs((_, p, q, u): (&str, &str, &str, &str), other: &str) -> [String; 2] {
    let run = |ns: &str, d: &str, a: &str| {
        format!("namespace {ns} {{ {d} template <class {a}> {} f({a} &&); }}", u.replace('$', a))
    };
    [run("p", p, "A"), run("q", q, other)]
}

/// Two declarations that print alike are two declarations, whatever their
/// kind, the order of the runs and the parameters' names.
#[test]
fn a_spelling_that_names_another_declaration_marks_the_record() {
    let dir = scratch("spelling-decls");
    let mut bad = Vec::new();
    for &row in DECLS {
        for other in ["A", "R"] {
            let [p, q] = decl_runs(row, other);
            for (a, b, uses) in [(&p, &q, ["p", "q"]), (&q, &p, ["q", "p"])] {
                // The templates' own runs, and those of `f<int>`: what an
                // expression names can be gone after substitution.
                let calls = uses.map(|n| format!("decltype({n}::f(0)) *{n}x;")).concat();
                let r = unit(&dir, 22, &format!("{DROPS}{a}\n{b}\n{calls}"));
                let bs: Vec<_> = r.iter().filter(|r| r.0 == "alias:bs").collect();
                assert_eq!(bs.len(), 2, "{}: {r:?}", row.0);
                for r in bs.iter().filter(|r| !r.2) {
                    bad.push(format!("{} ({other}): {} in {a}", row.0, r.1));
                }
            }
            // The same declaration through another parameter name.
            let u = row.3.replace('$', "R");
            let r = unit(
                &dir,
                22,
                &format!("{DROPS}{p}\nnamespace p {{ template <class R> {u} g(R &&); }}"),
            );
            assert!(!one(&r, "alias:bs", row.0).2, "{}: {r:?}", row.0);
        }
    }
    assert!(bad.is_empty(), "not marked:\n{}", bad.join("\n"));
    for (a, b) in [("p", "q"), ("q", "p")] {
        let uses = format!("decltype({a}::f(0)) *x; decltype({b}::f(0)) *y;");
        let r = unit(&dir, 22, &format!("{FOUND_LATER}{uses}"));
        assert!(r.iter().any(|r| r.0 == "alias:bs" && r.2), "{a}: {r:?}");
    }
    for (what, body, calls) in TWO_DECLS {
        let r = unit(&dir, 22, &format!("{DROPS}{body}"));
        assert!(r.iter().any(|r| r.0 == "alias:bs" && r.2), "{what}: {r:?}");
        if let Some(r) = instantiated(&dir, body, calls) {
            assert!(r.iter().all(|r| r.2), "{what}, instantiated: {r:?}");
        }
    }
}

#[test]
fn a_declaration_declared_again_does_not_mark_the_record() {
    let dir = scratch("spelling-one-decl");
    for (what, body, calls) in ONE_DECL {
        let r = unit(&dir, 22, &format!("{DROPS}{body}"));
        // `default:sub` is marked: `iter<T>` and `iter<first<A, t>>`.
        assert!(r.iter().any(|r| r.0 == "alias:bs"), "{what}: {r:?}");
        assert!(!r.iter().any(|r| r.0 == "alias:bs" && r.2), "{what}: {r:?}");
        if let Some(r) = instantiated(&dir, body, calls) {
            assert!(!r.iter().any(|r| r.2), "{what}, instantiated: {r:?}");
        }
    }
}

/// The records of `bs` that two calls add to `body`: the runs of the
/// templates' specializations. `None` where a row has no calls: there an
/// instantiation chooses one of the declarations and answers otherwise.
fn instantiated(dir: &Path, body: &str, [f, g]: &[&str; 2]) -> Option<Vec<(String, String, bool)>> {
    if f.is_empty() {
        return None;
    }
    let records = |body: &str| {
        let mut r = unit(dir, 22, &format!("{DROPS}{body}"));
        r.retain(|r| r.0 == "alias:bs");
        r
    };
    let before = records(body).len();
    let mut after = records(&format!("{body}\ndecltype({f}) *call_f; decltype({g}) *call_g;"));
    assert!(after.len() > before, "{body}: {after:?}");
    Some(after.split_off(before))
}

/// A constant parameter of a dependent type, `int` or `long`: every order of
/// the three runs gives one answer, although the first of them makes the
/// record. Were a dependent type equal to every type, the record of the
/// first template would leave the key unmarked.
#[test]
fn the_flag_does_not_depend_on_the_order_of_the_runs() {
    let dir = scratch("spelling-orders");
    let runs = ["T", "int", "long"]
        .map(|ty| format!("template <class T, {ty} N, class A> bs<firsta<A, N>> f(A);"));
    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let body = order.map(|i| &*runs[i]).join("\n");
        let head = "template <class T, auto N> using firsta = T;";
        let r = unit(&dir, 22, &format!("{DROPS}{head}\n{body}"));
        assert!(one(&r, "alias:bs", &body).2, "{body}: {r:?}");
    }
    // One class template's own run is always the first; the pattern's key is
    // another than its instantiations' (the depth of `A`).
    for (a, b) in [("int", "long"), ("long", "int")] {
        let body = format!(
            "template <class T, auto N> using firsta = T;
             template <class T> struct S {{ template <T N, class A> bs<firsta<A, N>> m(A); }};
             template struct S<{a}>; template struct S<{b}>;"
        );
        let r = unit(&dir, 22, &format!("{DROPS}{body}"));
        assert_eq!(r.iter().filter(|r| r.0 == "alias:bs" && r.2).count(), 1, "{body}: {r:?}");
    }
}

/// A row of the written-reference table names its target and says nothing of
/// what the target says (`spec/ast.md` §18.14), a key with `cert=1` included.
/// The type of the function differs between the two units and the dumps are
/// equal: IDENTICAL DUMPS DO NOT MEAN THAT NOTHING CHANGED. A client has to
/// compare the targets too.
#[test]
fn an_edit_inside_a_target_is_not_in_the_dump() {
    let dir = scratch("spelling-target-edit");
    let plain = "typedef $ t; t f(int);\n";
    let keyed = "struct M2 { typedef $ x; };
template <class R> using ax = typename R::x;
template <class R> ax<R> g(R);
decltype(g(M2())) *p; int k = sizeof(g(M2()));\n";
    for (text, target, cert) in [
        (plain, "'t' -> t@1:14", None),
        (
            keyed,
            "made=spec:2:43-2:44 type 'x' -> M2::x@1:26",
            Some("key=alias:ax@2:26<M2> rows=1 unaccounted=0 cert=1"),
        ),
    ] {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            for dump in ["-fkiln-dump-written-refs", "-fkiln-dump-written-ref-spellings"] {
                // One width, so no position moves.
                let [a, b] = ["int ", "long"].map(|ty| {
                    std::fs::write(dir.join("t.cpp"), text.replace('$', ty)).unwrap();
                    let args = ["-std=c++20", TARGET, compat, "-fsyntax-only", dump, "t.cpp"];
                    kiln(&dir, &args).stdout
                });
                assert_eq!(a, b);
                if dump == "-fkiln-dump-written-ref-spellings" {
                    assert!(a.contains(target), "{a}");
                    assert!(cert.is_none_or(|c| a.contains(c)), "{a}");
                }
            }
        }
    }
}

/// [`SHARED`] with the aliases that drop a constant and a template.
const SHARED_DROPS: &str = "\
template <class T, int N> using firstn = T;
template <class T, template <class...> class X> using firstx = T;
";

/// A row of [`DECLS`] as two alias templates that use [`SHARED`]'s `bs`.
fn shared_runs((_, p, q, u): (&str, &str, &str, &str), other: &str) -> [String; 2] {
    let run = |ns: &str, d: &str, a: &str| {
        let u = u.replace('$', a);
        format!("namespace {ns} {{ {d} template <class {a}> using f = {u}; }}")
    };
    [run("p", p, "A"), run("q", q, other)]
}

/// Every kind through one unit, at compat 19 too.
#[test]
fn a_default_argument_key_that_names_another_declaration_is_marked() {
    let dir = scratch("spelling-decls-shared");
    let file = dir.join("t.cpp");
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (&row, other) in DECLS.iter().flat_map(|r| [(r, "A"), (r, "R")]) {
            let [p, q] = shared_runs(row, other);
            for body in [format!("{p}\n{q}"), format!("{q}\n{p}")] {
                std::fs::write(&file, format!("{SHARED}{SHARED_DROPS}{body}\n")).unwrap();
                let args = ["-std=c++20", TARGET, compat, "-fsyntax-only", file.to_str().unwrap()];
                let r = parse(&args);
                assert!(one(&r, "default:bs", row.0).2, "{compat} {}: {body}: {r:?}", row.0);
            }
        }
    }
}

/// Every kind with the first run, or both, restored from a PCH.
#[test]
fn a_record_of_a_pch_names_its_declarations() {
    let dir = scratch("spelling-decls-pch");
    std::fs::write(dir.join("empty.cpp"), "").unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (&row, other) in DECLS.iter().flat_map(|r| [(r, "A"), (r, "R")]) {
            let [p, q] = shared_runs(row, other);
            let again = format!(
                "namespace p {{ template <class R> using g = {}; }}",
                row.3.replace('$', "R")
            );
            let head = format!("{SHARED}{SHARED_DROPS}{p}\n");
            std::fs::write(dir.join("one.h"), &head).unwrap();
            std::fs::write(dir.join("both.h"), format!("{head}{q}\n")).unwrap();
            std::fs::write(dir.join("other.cpp"), format!("{q}\n")).unwrap();
            std::fs::write(dir.join("again.cpp"), format!("{again}\n")).unwrap();
            let base = ["-std=c++20", TARGET, compat];
            for (header, users) in [
                ("one.h", &[("other.cpp", true), ("again.cpp", false)][..]),
                ("both.h", &[("empty.cpp", true)]),
            ] {
                let mk = ["-fkiln-written-ref-keys", "-x", "c++-header", header, "-o", "p.pch"];
                kiln(&dir, &[&base[..], &mk].concat());
                for &(user, real) in users {
                    let read = ["-fkiln-dump-written-ref-spellings", "-fsyntax-only", "-v"];
                    let read = [&base[..], &read, &["-include-pch", "p.pch", user]].concat();
                    let o = kiln(&dir, &read);
                    assert!(o.stderr.contains("snapshot matches; restoring it"), "{}", o.stderr);
                    let key = |l: &&str| l.contains("key=default:bs@") && l.contains(" arg[0]=");
                    let l: Vec<_> = o.stdout.lines().filter(key).collect();
                    assert_eq!(l.len(), 1, "{compat} {} {header}:\n{}", row.0, o.stdout);
                    let mark = l[0].contains(" order-dependent ");
                    assert_eq!(mark, real, "{compat} {} {header} {user}: {l:?}", row.0);
                }
            }
        }
    }
}

/// Imports the modules `names`, each built from `<name>.cppm`, into a unit
/// with `user`: its records, and whether every module had a declaration
/// image and was read from it (without one it is replayed).
/// `kiln++ -v`, which says that, is a run of its own on the files and arguments
/// of the parse that gives the records.
fn import(
    dir: &Path,
    compat: &str,
    names: &[&str],
    user: &str,
) -> (Vec<(String, String, bool)>, bool) {
    let mut args: Vec<String> =
        ["-std=c++20", TARGET, compat, "-fkiln-bmi-image"].map(str::to_owned).into();
    let strs = |v: &[String], more: &[&str]| -> Vec<String> {
        v.iter().cloned().chain(more.iter().map(|&a| a.to_owned())).collect()
    };
    let run = |v: Vec<String>| kiln(dir, &v.iter().map(String::as_str).collect::<Vec<_>>());
    let mut text = String::new();
    for n in names {
        let (src, pcm) = (format!("{n}.cppm"), format!("{n}.pcm"));
        run(strs(&args, &["-fkiln-written-ref-keys", "--precompile", &src, "-o", &pcm]));
        args.push(format!("-fmodule-file={n}={}", dir.join(pcm).display()));
        writeln!(text, "import {n};").unwrap();
    }
    let file = dir.join("u.cpp");
    std::fs::write(&file, format!("{text}{user}\n")).unwrap();
    args.extend(["-fsyntax-only".to_owned(), file.to_str().unwrap().to_owned()]);
    let v = run(strs(&args, &["-fkiln-written-ref-keys", "-v"]));
    let image = |n: &&str| v.stderr.contains(&format!("imported '{n}' from its declaration image"));
    let r = parse(&args.iter().map(String::as_str).collect::<Vec<_>>());
    (r, names.iter().all(image))
}

/// Every kind with the first run, or both, in a module's declaration image.
#[test]
fn a_record_of_a_module_image_names_its_declarations() {
    let dir = scratch("spelling-decls-image");
    let mut replayed = Vec::new();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (&row, other) in DECLS.iter().flat_map(|r| [(r, "A"), (r, "R")]) {
            let [p, q] = shared_runs(row, other);
            let again = format!("template <class R> using g = {};", row.3.replace('$', "R"));
            let both = format!("{p}\n{q}");
            for (unit, user, real) in [
                (&p, q.clone(), true),
                (&p, format!("namespace p {{ {again} }}"), false),
                (&both, String::new(), true),
            ] {
                let m = format!("export module m;\nexport {{\n{SHARED}{SHARED_DROPS}{unit}\n}}\n");
                std::fs::write(dir.join("m.cppm"), m).unwrap();
                let (r, image) = import(&dir, compat, &["m"], &user);
                let what = format!("{compat} {} {unit} | {user}", row.0);
                assert_eq!(one(&r, "default:bs", &what).2, real, "{what}: {r:?}");
                if !image && !replayed.contains(&row.0) {
                    replayed.push(row.0);
                }
            }
        }
    }
    // These kinds are not tested through an image, since the writer makes
    // none: "a dependent written name outside the image's bodies" (sizeof,
    // noexcept, variable template), "a requires-expression in a type", "an
    // expression the image does not carry yet" (offsetof). Their modules are
    // replayed. Every other kind is read from the image.
    assert_eq!(
        replayed,
        [
            "function in sizeof",
            "function in sizeof, looked up again later",
            "function in noexcept",
            "function in requires",
            "class in a type requirement",
            "function in a compound requirement",
            "constant in a nested requirement",
            "variable template",
            "member of a dependent offsetof",
        ]
    );
}

/// One declaration that two module files name, through a third module and
/// through a header in their global module fragments. Neither pair is read
/// from declaration images: one is refused for a specialization of another
/// module's template, one for its global module fragment. So no program
/// known here has two images with a record of one key; were an entity of two
/// images not merged, the mark would be one too many, never one missing.
#[test]
fn one_entity_of_two_module_files() {
    let dir = scratch("spelling-two-modules");
    let h = format!("{SHARED}{SHARED_DROPS}typedef int t;\nstruct k {{ int i; }};\n");
    std::fs::write(dir.join("h.h"), &h).unwrap();
    std::fs::write(dir.join("b.cppm"), format!("export module b;\nexport {{\n{h}\n}}\n")).unwrap();
    for used in ["t", "k"] {
        for (names, head) in [
            (&["b", "m", "n"][..], "export module $;\nimport b;\n"),
            (&["m", "n"], "module;\n#include \"h.h\"\nexport module $;\n"),
        ] {
            for n in ["m", "n"] {
                let text = format!(
                    "{}export template <class A> using f{n} = bs<first<A, {used}>>;\n",
                    head.replace('$', n)
                );
                std::fs::write(dir.join(format!("{n}.cppm")), text).unwrap();
            }
            let (r, read) = import(&dir, "-fclang-compat=22", names, "");
            assert!(!read, "{names:?}");
            assert!(!one(&r, "default:bs", used).2, "{names:?} {used}: {r:?}");
        }
    }
}

/// A typedef counts by its name and type, so two typedefs `t` of one type
/// leave the key unflagged, and an edit in place of either flags it, whichever
/// the record names.
#[test]
fn an_edit_that_parts_two_typedefs_flags_the_key() {
    let dir = scratch("spelling-typedef-edit");
    let run = |ns: &str, ty: &str, a: &str| {
        format!(
            "namespace {ns} {{ typedef {ty} t; template <class {a}> bs<first<{a}, t>> f({a} &&); }}"
        )
    };
    for other in ["A", "R"] {
        for (edited, kept) in [("q", "p"), ("p", "q")] {
            let flagged = ["int ", "long"].map(|ty| {
                let (e, k) = (run(edited, ty, other), run(kept, "int ", "A"));
                let (first, second) = if edited == "q" { (k, e) } else { (e, k) };
                let r = unit(&dir, 22, &format!("{first}\n{second}"));
                one(&r, "alias:bs", "typedef edit").2
            });
            assert_eq!(flagged, [false, true], "{other}: {edited} edited");
        }
    }
}

/// KNOWN GAP, WP-5889: an edit that only the flag shows. The member typedef
/// `t` of `S<int>` and `S<long>` is one name of one type; the edit gives
/// `S<long>`'s another one through an explicit specialization of `tr`.
/// `alias:bs`, whose alias drops `t`, keeps its rows, root, edges and outcome,
/// and so does every other line of the dump. With the constrained `firstc` a
/// call then chooses another function. WHEN THIS TEST FAILS because the dumps
/// differ in more than the flag, the gap is closed. Through a PCH the flag does
/// not move at compat 19: a parse with keys only substitutes an alias once per
/// canonical argument list there, so nothing compares the second use
/// (WP-5709); the parse that prints the dump runs it again.
#[test]
fn an_edit_of_a_specializations_member_typedef_moves_only_the_flag() {
    let dir = scratch("spelling-member-typedef-edit");
    std::fs::write(dir.join("empty.cpp"), "").unwrap();
    let [int, long] = ["template struct S<int>;\n", "template struct S<long>;\n"];
    for (alias, other) in [
        ("template <class T, class U> using firstc = T;", ""),
        (
            "template <class T, class U> requires (sizeof(U) == 4) using firstc = T;",
            " static char f(...);",
        ),
    ] {
        for order in [[int, long], [long, int]] {
            for (compat, through_pch, moves) in [
                ("-fclang-compat=22", false, 1),
                ("-fclang-compat=22", true, 1),
                ("-fclang-compat=19", false, 1),
                ("-fclang-compat=19", true, 0),
            ] {
                let base = ["-std=c++20", TARGET, compat, "-fsyntax-only"];
                let [b, a] = ["int ", "long"].map(|ty| {
                    let body = format!(
                        "{HEAD}{alias}
template <class T> struct tr {{ typedef int type; }};
template <> struct tr<long> {{ typedef {ty} type; }};
template <class T> struct S {{ typedef typename tr<T>::type t;
template <class A> static bs<firstc<A, t>> f(A &&);{other} }};
{}{}",
                        order[0], order[1]
                    );
                    std::fs::write(dir.join("h.h"), body).unwrap();
                    let mk = ["-fkiln-written-ref-keys", "-x", "c++-header", "h.h", "-o", "p.pch"];
                    kiln(&dir, &[&base[..3], &mk].concat());
                    // The call shows what the edit does.
                    let size = "static_assert(sizeof(S<long>::f(0)) == 1);
template <class T> constexpr bool is_char = false;
template <> constexpr bool is_char<char> = true;
static_assert(is_char<decltype(S<long>::f(0))> == CHOSEN);\n";
                    let chosen = !other.is_empty() && ty == "long";
                    std::fs::write(dir.join("u.cpp"), size.replace("CHOSEN", &chosen.to_string()))
                        .unwrap();
                    kiln(&dir, &[&base[..], &["-include-pch", "p.pch", "u.cpp"]].concat());
                    let from = ["-include", "-include-pch"][usize::from(through_pch)];
                    let header = ["h.h", "p.pch"][usize::from(through_pch)];
                    let dump = ["-fkiln-dump-written-ref-spellings", from, header, "empty.cpp"];
                    kiln(&dir, &[&base[..], &dump].concat()).stdout
                });
                let key = "key=alias:bs@";
                assert!(b.contains(key), "{b}");
                let marks = |d: &str| {
                    d.lines()
                        .filter(|l| l.contains(key) && l.contains(" order-dependent arg[0]="))
                        .count()
                };
                assert_eq!(
                    (marks(&b), marks(&a)),
                    (0, moves),
                    "{compat} {through_pch} {alias}:\n{a}"
                );
                let unflagged = |d: &str| d.replace(" order-dependent", "");
                assert_eq!(unflagged(&b), unflagged(&a), "{compat} {through_pch} {alias}");
            }
        }
    }
}

const HIDDEN: &str = "\
template <class T> struct wr { };
template <class T> using pk = wr<T>;
template <class T> using al = pk<T>;
template <class T, class X = wr<T>> struct dd { };
template <class T> using ad = dd<T>;
template <class T> struct w { };
template <class T, class U = int> struct d { };
struct M { typedef int x; };
namespace p { typedef int t; typedef int k; typedef M s; typedef int arr[3]; enum { n = 3 }; }
namespace q { typedef long t; typedef int j; typedef M r; typedef int brr[3]; enum { m = 3 }; }
template <class T> using mx = pk<typename T::x>;
template <class T> using sz = pk<decltype(sizeof(T))>;
";

/// The printer writes some types as they are written and others in their
/// canonical form. The comparison reads the declarations that the text names
/// and no others: a typedef behind a canonical text is no difference. One row
/// per place where the printer decides: the place, two uses, the key, and
/// whether it is flagged.
#[test]
fn a_name_that_the_text_does_not_hold_does_not_mark_the_record() {
    let dir = scratch("spelling-hidden-names");
    let mut bad = Vec::new();
    for (what, a, b, key, real) in [
        ("substituted: canonical", "using $ = al<p::k>;", "using $ = al<q::j>;", "alias:pk", false),
        (
            "substituted, dependent: as written",
            "template <class A> ad<first<A, p::t>> $(A);",
            "template <class A> ad<first<A, q::t>> $(A);",
            "default:dd",
            true,
        ),
        (
            "argument of a substituted specialization: canonical",
            "using $ = al<w<first<int, p::t>>>;",
            "using $ = al<w<first<int, q::t>>>;",
            "alias:pk",
            false,
        ),
        (
            "argument of a written specialization: as written",
            "using $ = pk<w<first<int, p::t>>>;",
            "using $ = pk<w<first<int, q::t>>>;",
            "alias:pk",
            true,
        ),
        (
            "substituted alias specialization: canonical",
            "using $ = al<first<int, p::t>>;",
            "using $ = al<first<int, q::t>>;",
            "alias:pk",
            false,
        ),
        (
            "written alias specialization: as written",
            "using $ = pk<first<int, p::t>>;",
            "using $ = pk<first<int, q::t>>;",
            "alias:pk",
            true,
        ),
        (
            "default argument, substituted: left out",
            "using $ = al<d<int>>;",
            "using $ = al<d<int, p::k>>;",
            "alias:pk",
            false,
        ),
        (
            "default argument, written: shown where it is written",
            "using $ = pk<d<int>>;",
            "using $ = pk<d<int, p::k>>;",
            "alias:pk",
            true,
        ),
        ("qualifier: canonical", "using $ = mx<p::s>;", "using $ = mx<q::r>;", "alias:pk", false),
        ("type in a `decltype`", "using $ = sz<p::k>;", "using $ = sz<q::j>;", "alias:pk", false),
        (
            "a `decltype` itself: its operand's place counts",
            "using $ = pk<decltype(sizeof(p::t))>;",
            "using $ = pk<decltype(sizeof(q::t))>;",
            "alias:pk",
            true,
        ),
        (
            "array size: its number",
            "using $ = pk<int[p::n]>;",
            "using $ = pk<int[q::m]>;",
            "alias:pk",
            false,
        ),
        (
            "array parameter: adjusted",
            "using $ = pk<void(p::arr)>;",
            "using $ = pk<void(q::brr)>;",
            "alias:pk",
            false,
        ),
    ] {
        for (x, y) in [(a, b), (b, a)] {
            let body = format!("{HIDDEN}{}\n{}", x.replace('$', "u1"), y.replace('$', "u2"));
            let r = unit(&dir, 22, &body);
            let of_key: Vec<_> = r.iter().filter(|r| r.0 == key).collect();
            assert!(!of_key.is_empty(), "{what}: {r:?}");
            if of_key.iter().any(|r| r.2) != real {
                bad.push(format!("{what}, expected {real}: {of_key:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Expressions of which the text leaves something out: what it is, the second
/// parameter of one template, the use, and that parameter's arguments in two
/// instantiations. Both print the text and are written at one place.
const LEFT_OUT: &[(&str, &str, &str, &str, &str)] = &[
    ("number of types", "class... U", "firstn<A, sizeof...(U)>", "char", "char, char"),
    ("number of values", "int... N", "firstn<A, sizeof...(N) + 1>", "1", "1, 2"),
    ("no element", "class... U", "firstn<A, sizeof...(U)>", "", "char"),
    ("element of a pack", "int... N", "firstn<A, N...[0]>", "1", "2"),
    ("type of a constant", "auto N", "firstn<A, N>", "(short)1", "1"),
    ("two types without a suffix", "auto N", "firstn<A, N + 0>", "(short)1", "(__int128)1"),
    ("type of a character", "auto N", "firstn<A, N>", "(signed char)1", "(unsigned char)1"),
    ("type of an argument", "auto N", "first<A, va<N>>", "(short)1", "1"),
    ("null pointers", "auto N", "first<A, va<N>>", "(int *)0", "(char *)0"),
    ("null pointers in an operand", "auto N", "firstn<A, (N)>", "(int *)0", "nullptr"),
    ("pointers to one variable", "auto N", "first<A, va<N>>", "&gl", "(const int *)&gl"),
    ("pointers in an operand", "auto N", "firstn<A, (N)>", "&gl", "(void *)&gl"),
    ("null member pointers", "auto N", "first<A, va<N>>", "(int M::*)0", "(char M::*)0"),
    ("answer of requires", "class U", "firstn<A, requires { U().n; }>", "M", "int"),
    ("answer, negated", "class U", "firstn<A, !requires { U().n; }>", "M", "int"),
    ("answer in noexcept", "class U", "firstn<A, noexcept(requires { U().n; })>", "M", "int"),
    ("type of a compound literal", "class U", "firstn<A, sizeof((U[]){1}) + 0>", "char", "int"),
    ("value in `?:`", "int N", "firstn<A, (N ?: 1)>", "1", "2"),
    ("index in offsetof", "int N", "firstn<A, __builtin_offsetof(M, a[N])>", "1", "2"),
    ("value in throw", "int N", "firstn<A, sizeof(true ? 1 : throw N)>", "1", "2"),
    ("list in parentheses", "int N", "firstn<A, sizeof(M(N))>", "1", "2"),
];

/// Two templates whose uses print alike.
const LEFT_OUT_OF_TWO: &[(&str, &str, &str, bool)] = &[
    (
        "compound literals",
        "firstn<$, sizeof((int[]){1}) + sizeof($)>",
        "firstn<$, sizeof((int[]){1, 2}) + sizeof($)>",
        true,
    ),
    ("`?:`", "firstn<$, (sizeof($) ?: 1)>", "firstn<$, (sizeof($) ?: 2)>", true),
    (
        "constant index in offsetof",
        "firstn<$, __builtin_offsetof(M, a[1]) + sizeof($)>",
        "firstn<$, __builtin_offsetof(M, a[2]) + sizeof($)>",
        true,
    ),
    ("a cast shows it", "firstn<$, (long)1>", "firstn<$, (long)1>", false),
];

const LEFT_OUT_HEAD: &str = "\
template <class T, auto N> using firstn = T;
struct M { int n; int a[4]; };
template <auto N> struct va { };
extern int gl;
";

/// The two runs of a key are compared by what the text leaves out too: the
/// value of `sizeof...(U)`, the answer of `requires { }`, the inside of `...`.
#[test]
fn what_the_text_leaves_out_marks_the_record() {
    let dir = scratch("spelling-left-out");
    let mut bad = Vec::new();
    let mut check = |what: &str, body: String, real: bool| {
        let r = cxx26(&dir, &format!("{LEFT_OUT_HEAD}{body}"));
        let bs: Vec<_> = r.iter().filter(|r| r.0 == "alias:bs" && !r.1.contains('A')).collect();
        assert!(!bs.is_empty(), "{what}: {r:?}");
        if bs.iter().any(|r| r.2) != real {
            bad.push(format!("{what}, expected {real}: {bs:?}"));
        }
    };
    for (what, head, u, a, b) in LEFT_OUT {
        for (a, b) in [(a, b), (b, a)] {
            let call = |x: &str, args: &str| {
                let comma = if args.is_empty() { "" } else { ", " };
                format!("decltype(f<int{comma}{args}>(0)) *{x};\n")
            };
            let f = format!("template <class A, {head}> bs<{u}> f(A);\n");
            check(what, format!("{f}{}{}", call("x", a), call("y", b)), true);
        }
    }
    for (what, u, v, real) in LEFT_OUT_OF_TWO {
        for (u, v) in [(u, v), (v, u)] {
            let run = |f: &str, u: &str| {
                format!("template <class A> bs<{}> {f}(A);\n", u.replace('$', "A"))
            };
            let uses = "decltype(f(0)) *x; decltype(g(0)) *y;";
            check(what, format!("{}{}{uses}", run("f", u), run("g", v)), *real);
        }
    }
    // Two packs of one length are no difference.
    let packs = "\
template <class A, class... U> bs<firstn<A, sizeof...(U)>> f(A);
template <class A, class... U> bs<firstn<A, sizeof...(U)>> g(A);
decltype(f<int, char>(0)) *x; decltype(g<int, long>(0)) *y;";
    check("two packs of one length", packs.to_owned(), false);
    // A statement expression stands only in a function's body.
    for (a, b) in [(1, 2), (2, 1)] {
        let f = "template <class A, int N> int f(A) { bs<firstn<A, ({ N; })>> *p = 0; return 0; }";
        let calls = format!("int x = f<int, {a}>(0), y = f<int, {b}>(0);");
        check("a statement expression", format!("{f}\n{calls}"), true);
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// [`unit`] at C++26 and level 22.
fn cxx26(dir: &Path, body: &str) -> Vec<(String, String, bool)> {
    let file = dir.join("t.cpp");
    std::fs::write(&file, format!("{HEAD}{body}\n")).unwrap();
    parse(&["-std=c++26", TARGET, "-fsyntax-only", file.to_str().unwrap()])
}

/// Uses whose comparison reads a place, and whether a module that holds them
/// gets a declaration image.
const PLACES: &[(&str, bool, bool)] = &[
    ("firstn<A, requires { A(); }>", false, true),
    ("first<A, decltype(A())>", true, true),
    ("firstn<A, sizeof((A[]){1})>", false, false),
];

/// A place read from a PCH, from a replayed module and from a module's image
/// is the place of the later runs: the uses of `f<int, char>` in the header or
/// module and of `f<int, long>` in its user are one place. A use written again
/// elsewhere is another one.
#[test]
fn a_place_is_one_place_in_a_pch_and_in_a_module() {
    let dir = scratch("spelling-places");
    let (first, again) = ("f<int, char> *x;", "f<int, long> *y;");
    for &(u, has_image, counts) in PLACES {
        let f = |name: &str| format!("template <class A, class B> using {name} = bs<{u}>;");
        let decls = format!("{SHARED}{SHARED_DROPS}{}\n", f("f"));
        std::fs::write(dir.join("t.h"), format!("{decls}extern {first}\n")).unwrap();
        let module = format!("export module m;\nexport {{\n{decls}extern {first}\n}}\n");
        std::fs::write(dir.join("m.cppm"), module).unwrap();
        let base = ["-std=c++20", TARGET];
        let mk = ["-fkiln-written-ref-keys", "-x", "c++-header", "t.h", "-o", "t.pch"];
        kiln(&dir, &[&base[..], &mk].concat());
        for (user, real) in [
            (again.to_owned(), false),
            (format!("{} {}", f("g"), again.replace("f<", "g<")), counts),
        ] {
            std::fs::write(dir.join("use.cpp"), format!("{user}\n")).unwrap();
            let read = ["-fkiln-dump-written-ref-spellings", "-fsyntax-only", "-v"];
            let o = kiln(&dir, &[&base[..], &read, &["-include-pch", "t.pch", "use.cpp"]].concat());
            assert!(o.stderr.contains("snapshot matches; restoring it"), "{}", o.stderr);
            let key = |l: &&str| {
                l.contains("key=default:bs@") && l.contains("<int>#1 ") && l.contains(" arg[0]=")
            };
            let l: Vec<_> = o.stdout.lines().filter(key).collect();
            assert_eq!(l.len(), 1, "{u}: {}", o.stdout);
            assert_eq!(l[0].contains(" order-dependent "), real, "PCH, {u}, {user}: {l:?}");
            let (r, image) = import(&dir, "-fclang-compat=22", &["m"], &user);
            assert_eq!(image, has_image, "{u}");
            let bs: Vec<_> =
                r.iter().filter(|r| r.0 == "default:bs" && r.1.contains("int")).collect();
            assert_eq!(bs.len(), 1, "{u}: {r:?}");
            assert_eq!(bs[0].2, real, "module, image {image}, {u}, {user}: {r:?}");
        }
    }
}

/// A place is compared and never kept: one program at other source locations
/// dumps the same, from the unit and from its PCH.
#[test]
fn a_place_is_not_in_a_record() {
    let dir = scratch("spelling-not-stored");
    let uses = PLACES
        .iter()
        .enumerate()
        .map(|(i, (u, ..))| {
            format!(
                "template <class A, class B> bs<{u}> f{i}(A);
                 template <class A, class B> bs<{u}> g{i}(A);
                 extern decltype(f{i}<int, char>(0)) *x{i}; extern decltype(f{i}<int, long>(0)) *y{i};
                 extern decltype(g{i}<int, char>(0)) *z{i};\n"
            )
        })
        .collect::<Vec<_>>()
        .concat();
    let mut dumps = Vec::new();
    for pad in [0, 5000] {
        let sub = dir.join(format!("at{pad}"));
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("pad.h"), format!("//{}\n", "x".repeat(pad))).unwrap();
        let text = format!(
            "#include \"pad.h\"\n{HEAD}template <class T, int N> using firstn = T;\n{uses}"
        );
        std::fs::write(sub.join("t.h"), text).unwrap();
        std::fs::write(sub.join("empty.cpp"), "").unwrap();
        let base = ["-std=c++20", TARGET];
        let mk = ["-fkiln-written-ref-keys", "-x", "c++-header", "t.h", "-o", "t.pch"];
        kiln(&sub, &[&base[..], &mk].concat());
        let read = ["-fkiln-dump-written-ref-spellings", "-fsyntax-only", "-v"];
        let pch = kiln(&sub, &[&base[..], &read, &["-include-pch", "t.pch", "empty.cpp"]].concat());
        assert!(pch.stderr.contains("snapshot matches; restoring it"), "{}", pch.stderr);
        let text = kiln(&sub, &[&base[..], &read, &["-include", "t.h", "empty.cpp"]].concat());
        assert!(pch.stdout.contains(" order-dependent "), "{}", pch.stdout);
        dumps.push((pch.stdout, text.stdout));
    }
    assert_eq!(dumps[0], dumps[1]);
}

/// What the rows' forms are written with, on top of a head that has `bs` and
/// `first`.
const ROWS: &str = "\
template <class T, int N> using firstn = T;
template <class T, template <class...> class X> using firstx = T;
";
/// What the forms name, besides a row's own declarations.
const NAMED: &str = "\
namespace z {
  struct K { int m; int n; K(); K(int); K(int, int); };
  extern K k;
  struct M { int a; int b; int x[4]; };
  struct S { };
  union U { int a; int b; };
}
";

/// The use of `bs` by the template parameter `p` that prints `...` for the
/// expression `x`: a conditional with an omitted operand has no text.
fn hidden(p: &str, x: &str) -> String {
    format!("bs<firstn<{p}, (sizeof(({x})) ?: 1) + sizeof({p})>>")
}

/// Checks the one record of `bs`'s key in `body`, at 22 its alias's and at 19
/// the default argument's, which a parse with keys only compares there too.
fn check_row(dir: &Path, what: &str, std: u32, body: &str, real: bool) {
    let file = dir.join("t.cpp");
    let std = format!("-std=c++{std}");
    for (compat, head, key) in [(22, HEAD, "alias:bs"), (19, SHARED, "default:bs")] {
        std::fs::write(&file, format!("{head}{ROWS}{body}\n")).unwrap();
        let level = format!("-fclang-compat={compat}");
        let r = parse(&[&std, TARGET, &level, "-w", "-fsyntax-only", file.to_str().unwrap()]);
        // An instantiated row has the pattern's key and `int`'s.
        let l: Vec<_> = r.iter().filter(|r| r.0 == key).collect();
        assert!(!l.is_empty(), "{what} at {compat}: no {key}: {r:?}");
        let texts: std::collections::BTreeSet<_> = l.iter().map(|r| &r.1).collect();
        assert_eq!(texts.len(), l.len(), "{what} at {compat}: {l:?}");
        assert_eq!(l.iter().any(|r| r.2), real, "{what} at {compat}: {l:?}");
    }
}

/// Each thing that the comparison reads, on its own: the two forms print one
/// text. A walk that does not read it fails the row (the pull request says how
/// that was shown).
#[test]
fn every_part_of_a_form_counts() {
    let dir = scratch("spelling-parts");
    for (what, decls, [p, q], [x, y], real) in key_spelling_rows::PAIRS {
        let (x, y) = (hidden("A", &x.replace('$', "A")), hidden("R", &y.replace('$', "R")));
        let body = format!(
            "{NAMED}{decls}
             namespace p {{ {p} template <class A> {x} f(A &&); }}
             namespace q {{ {q} template <class R> {y} f(R &&); }}"
        );
        check_row(&dir, what, 20, &body, *real);
    }
}

#[test]
fn every_part_of_a_unit_counts() {
    let dir = scratch("spelling-units");
    for &(what, std, unit, real) in key_spelling_rows::UNITS {
        let mut body = NAMED.to_owned();
        for (i, part) in unit.split('$').enumerate() {
            match part.split_once(':') {
                Some((p, x)) if i % 2 == 1 => body += &hidden(p, x),
                _ => body += part,
            }
        }
        check_row(&dir, what, std, &body, real);
    }
}

/// The programs that an edit of one declaration parts, with the parameters
/// under two names and under one.
#[test]
fn an_edit_that_parts_two_forms_marks_the_record() {
    let dir = scratch("spelling-edits");
    for &(what, unit, real) in key_spelling_rows::EDITS {
        for (a, b) in [("A", "R"), ("A", "A")] {
            check_row(&dir, what, 20, &unit.replace("@1", a).replace("@2", b), real);
        }
    }
}

/// A form is read to its end, however deep: here one number, 70 levels down.
#[test]
fn a_difference_deep_in_a_form_marks_the_record() {
    let dir = scratch("spelling-deep");
    for (last, real) in [("3", true), ("2", false)] {
        let deep = |x: &str| format!("{}{x}{}", "(".repeat(70), " + 1)".repeat(70));
        let body = format!(
            "template <class A> {} f(A &&);
             template <class R> {} g(R &&);",
            hidden("A", &deep("2")),
            hidden("R", &deep(last))
        );
        check_row(&dir, "70 levels", 20, &body, real);
    }
}

/// Before C++17 an exception specification is no part of a type, but a typedef
/// and a function parameter keep it, and `noexcept` of a call reads it.
#[test]
fn an_exception_specification_counts_where_the_type_lacks_it() {
    let dir = scratch("spelling-exceptions");
    let file = dir.join("t.cpp");
    let typedef = |t: &str| (format!("typedef decltype({t}) t;"), String::new());
    let parm = |s: &str| (String::new(), format!(", void (*t)(){s}"));
    for (p, q, real) in [
        (typedef("&f1"), typedef("&f2"), true),
        (typedef("&f2"), typedef("&f2"), false),
        (parm(" noexcept"), parm(""), true),
        (parm(""), parm(""), false),
    ] {
        let run = |ns: &str, a: &str, (d, x): &(String, String)| {
            let call = if x.is_empty() { "t()()" } else { "t()" };
            let u = format!("bs<firstn<{a}, noexcept({call}) + sizeof({a})>>");
            format!("namespace {ns} {{ {d} template <class {a}> auto f({a}{x}) -> {u}; }}\n")
        };
        let runs = [run("p", "A", &p), run("q", "R", &q)].concat();
        let body = format!("{SHARED}{ROWS}void f1() noexcept; void f2();\n{runs}");
        std::fs::write(&file, body).unwrap();
        for std in ["-std=c++14", "-std=c++17"] {
            for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
                let args = [std, TARGET, compat, "-w", "-fsyntax-only", file.to_str().unwrap()];
                assert_eq!(
                    one(&parse(&args), "default:bs", &runs).2,
                    real,
                    "{std} {compat}: {runs}"
                );
            }
        }
    }
    // The typedef as an argument: no expression reads the specification, so
    // before C++17 nothing else in the form parts the two uses.
    for (p, q, real) in [(" noexcept", "", true), ("", "", false)] {
        let run = |ns: &str, a: &str, s: &str| {
            let t = format!("void f(){s}; typedef decltype(&f) t;");
            format!("namespace {ns} {{ {t} template <class {a}> bs<first<{a}, t>> g({a}); }}\n")
        };
        for other in ["A", "R"] {
            let runs = [run("p", "A", p), run("q", other, q)].concat();
            std::fs::write(&file, format!("{SHARED}{runs}")).unwrap();
            for std in ["-std=c++14", "-std=c++17"] {
                for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
                    let args = [std, TARGET, compat, "-w", "-fsyntax-only", file.to_str().unwrap()];
                    assert_eq!(
                        one(&parse(&args), "default:bs", &runs).2,
                        real,
                        "{std} {compat}: {runs}"
                    );
                }
            }
        }
    }
}

/// The answer of `noexcept` on its own: without sized deallocation the class
/// that is completed between the uses changes nothing else.
#[test]
fn an_answer_of_noexcept_counts() {
    let dir = scratch("spelling-noexcept");
    let file = dir.join("t.cpp");
    for (destructor, real) in [("~I() noexcept(false);", true), ("", false)] {
        let run = |a: &str, f: &str| {
            let u = format!("bs<firstn<{a}, noexcept(delete i) + sizeof({a})>>");
            format!("template <class {a}> {u} {f}({a});\n")
        };
        let (p, q) = (run("A", "f"), run("R", "g"));
        let body =
            format!("{SHARED}{ROWS}struct I; extern I *i;\n{p}struct I {{ {destructor} }};\n{q}");
        std::fs::write(&file, &body).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let f = file.to_str().unwrap();
            let sized = "-fno-sized-deallocation";
            let r = parse(&["-std=c++20", sized, TARGET, compat, "-w", "-fsyntax-only", f]);
            assert_eq!(one(&r, "default:bs", &body).2, real, "{compat}: {body}");
        }
    }
}

/// One typedef, declared twice with one name and one type: an attribute that
/// changes no answer leaves the record unmarked, any other one marks it.
#[test]
fn an_attribute_of_a_typedef_counts_unless_it_is_known_to_be_harmless() {
    let dir = scratch("spelling-attributes");
    for (attr, real) in [
        ("nodebug", false),
        ("unused", false),
        ("deprecated", false),
        ("aligned(4)", true),
        ("may_alias", true),
        // Not an attribute of the typedef: the type is another one.
        ("vector_size(16)", false),
        ("annotate(\"a\")", true),
    ] {
        // On the typedef that is used, and on one it is made of.
        for t in [
            format!("typedef int t __attribute__(({attr}));"),
            format!("typedef int u __attribute__(({attr})); typedef u *t;"),
        ] {
            let body = format!(
                "namespace p {{ {t} template <class A> bs<first<A, t>> f(A &&); }}
                 namespace q {{ {t} template <class A> bs<first<A, t>> f(A &&); }}"
            );
            check_row(&dir, &t, 20, &body, real);
        }
    }
    let two = |p: &str, q: &str| {
        format!(
            "namespace p {{ {p} template <class A> bs<first<A, t>> f(A &&); }}
             namespace q {{ {q} template <class A> bs<first<A, t>> f(A &&); }}"
        )
    };
    let t = "typedef int t [[maybe_unused]];";
    check_row(&dir, t, 20, &two(t, t), false);
    let t = "typedef int t __attribute__((vector_size(16)));";
    check_row(&dir, t, 20, &two(t, &t.replace("16", "8")), true);
}
