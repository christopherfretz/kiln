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
