//! Substitution keys whose text names a closure of the type of a template
//! parameter (`decltype([] {}) V`; spec/ast.md §18.14.6, WP-6265). The
//! closure's scope is the parameter and the parameter's type is the closure,
//! which was an endless recursion in the keyed dump and in the verifier.
//!
//! The key texts of one header are the same as text, through a PCH and
//! through both kinds of module file, and the other printers that name such
//! a closure (names of symbols and of debug information, the AST dump,
//! messages) print the units too.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

const HEADER: &str = "\
template <class D> constexpr int call(D d) { return d(0); }
template <class A, class B> struct P { A a; B b; };
// Two closures in one parameter's type, one in the next parameter's.
template <class X, P<decltype([](X) { return 1; }), decltype([](X) { return 2; })> V = {},
          decltype([](X) { return 3; }) W = {}>
using al = P<P<decltype(V.a), decltype(V.b)>, decltype(W)>;
template <class X, decltype([](int) { return 4; }) V = {}> concept cc = sizeof(X) == 4 && sizeof(V) == 1;
template <class X, const decltype([](X) { return 1; }) *V = nullptr> constexpr bool ptr(X) { return V == nullptr; }
template <class X, decltype([](X) { return 1; }) V = {}> inline constexpr int var = call(V);
template <class T> struct S {
  template <class X, const decltype([](T, X) { return 9; }) *V = nullptr> static constexpr bool no(X) { return V == nullptr; }
};
";
const USE: &str = "\
al<int> a;
al<char> b;
static_assert(call(a.b) == 3);
static_assert(cc<int>);
static_assert(ptr(0) && ptr('a'));
static_assert(var<int> == 1);
static_assert(S<int>::no(1) && S<int>::no('a') && S<long>::no(1));
";

const NO_IMAGE: &str = "(no declaration image: a lambda expression in a type)";

struct Out {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(dir: &Path, args: &[&str], verify: bool) -> Out {
    let bin: PathBuf = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mut c = Command::new(bin);
    c.args(args).current_dir(dir).stdin(Stdio::null()).env_remove("KILN_VERIFY_WRITTEN_REFS");
    if verify {
        c.env("KILN_VERIFY_WRITTEN_REFS", "1");
    }
    let o = c.output().unwrap();
    Out {
        code: o.status.code(),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    let o = run(dir, args, true);
    assert_eq!(o.code, Some(0), "kiln++ {args:?}\n{}", o.stderr);
    o
}

/// The texts of the keys of a keyed dump, sorted and each once.
fn key_texts(dump: &str) -> Vec<String> {
    let mut v: Vec<String> = dump
        .lines()
        .filter_map(|l| l.strip_prefix("keys  key=")?.split_once(" rows="))
        .map(|(key, _)| key.to_owned())
        .collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn a_key_text_is_the_same_in_every_carrier() {
    let dir = scratch("closure-parameter-keys");
    let write = |name: &str, text: String| std::fs::write(dir.join(name), text).unwrap();
    write("h.h", HEADER.to_owned());
    write("use.cpp", USE.to_owned());
    write("text.cpp", format!("#include \"h.h\"\n{USE}"));
    // A constant result is what a module file of kind 2 carries.
    write(
        "m.cppm",
        "\
export module m;
export {
#include \"h.h\"
}
constexpr int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
export inline constexpr int k = fib(12);
"
        .to_owned(),
    );
    write("user.cpp", format!("import m;\n{USE}"));
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let base = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
        let dump = ["-fkiln-dump-written-refs", "-fsyntax-only"];
        let ok = |args: &[&str]| kiln(&dir, &[&base[..], args].concat());
        let texts = |args: &[&str]| key_texts(&ok(&[&dump[..], args].concat()).stdout);

        let text = texts(&["text.cpp"]);
        for (what, n) in [("alias:al@", 2), ("(lambda #", 4)] {
            let found = text.iter().filter(|k| k.contains(what)).count();
            assert!(found >= n, "{compat} {what}: {text:#?}");
        }

        ok(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        let o = ok(&["-v", "-fsyntax-only", "-include-pch", "h.pch", "use.cpp"]);
        assert!(o.stderr.contains("snapshot matches; restoring it"), "{}", o.stderr);
        assert_eq!(texts(&["-include-pch", "h.pch", "use.cpp"]), text, "{compat} PCH");

        // Both kinds of module file. A declaration image refuses a unit with
        // a lambda-expression in a type, so the importer replays it and no
        // image holds such a closure.
        for kind in ["1", "2"] {
            let kind_flag = format!("-fkiln-bmi-kind={kind}");
            let build = [kind_flag.as_str(), "-fkiln-bmi-image", "--precompile", "m.cppm"];
            let o = ok(&[&["-v"][..], &build, &["-o", "m.pcm"]].concat());
            assert!(o.stderr.contains(&format!("'m.pcm' as kind {kind}")), "{}", o.stderr);
            if kind == "2" {
                assert!(o.stderr.contains(NO_IMAGE), "{}", o.stderr);
            }
            let read = ["-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "user.cpp"];
            assert_eq!(texts(&read), text, "{compat} kind {kind}");
        }
    }
}

/// Every printer ends on each shape, and a constraint that is not
/// satisfied is an ordinary error.
#[test]
fn every_printer_ends() {
    let dir = scratch("closure-parameter-printers");
    std::fs::write(
        dir.join("a.cpp"),
        format!("{HEADER}{USE}int run() {{ return ptr(0) + S<int>::no(1); }}\n"),
    )
    .unwrap();
    let bad = "\
template <class D> int call(D d) { return d(0); }
template <class T> struct S {
  template <class X, decltype([](auto) requires (sizeof(X) == 9) { return 1; }) V = {}>
  static int no(X) { return call(V); }
};
int a = S<int>::no(1);
";
    std::fs::write(dir.join("bad.cpp"), bad).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for args in [
            &["-fsyntax-only", "-fdump-ast"][..],
            &["-fsyntax-only", "-fkiln-dump-written-refs"],
            &["-fsyntax-only", "-fkiln-dump-written-refs", "-fkiln-written-ref-keys"],
            &["-fsyntax-only", "-fkiln-dump-expr-extents"],
            &["-S", "-emit-llvm", "-g", "-o", "-"],
        ] {
            for verify in [false, true] {
                let args = [&["-std=c++20", compat], args].concat();
                let o = run(&dir, &[&args[..], &["a.cpp"]].concat(), verify);
                assert_eq!(o.code, Some(0), "{args:?} verify={verify}\n{}", o.stderr);
                let o = run(&dir, &[&args[..], &["bad.cpp"]].concat(), verify);
                assert_eq!(o.code, Some(1), "{args:?} verify={verify}\n{}", o.stderr);
                let error = "no matching function for call to object of type 'S<int>::(lambda at bad.cpp:3:31)'";
                assert!(o.stderr.contains(error), "{args:?}\n{}", o.stderr);
            }
        }
    }
}
