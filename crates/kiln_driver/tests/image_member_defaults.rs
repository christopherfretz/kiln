//! WP-5040: the default arguments of the members of a class template
//! specialization the module interface instantiates survive the
//! module's declaration image ([temp.inst]/12, [dcl.fct.default]/4,
//! [module.import]; spec/modules.md §11.11 "Forms carried by WP-5040").
//!
//! The importer instantiates such a specialization with its record,
//! before the image's bodies, which bring the pattern's default
//! arguments: each member function's default then has to be deferred as
//! pending, or a call that needs it is rejected ("too few arguments").
//! For each member kind, at `-fclang-compat=19` and `22`, the unit
//! importing the image must compile as the unit replaying the module's
//! source does: accepted, with the same written-reference dump (with and
//! without substitution keys), and accepted from an image made without
//! the table.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    let o =
        Command::new(kilnpp()).args(args).current_dir(dir).stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr,
    }
}

/// Builds module `mo` (`unit`) into a declaration image and compiles
/// `main` against it and against a replay of the source, at both
/// clang-compat levels; returns the image import's dumps.
fn image_matches_replay(name: &str, unit: &str, main: &str) -> Vec<String> {
    let dir = scratch(name);
    std::fs::write(dir.join("mo.cppm"), unit).unwrap();
    std::fs::write(dir.join("ui.cpp"), main).unwrap();
    let mut dumps = Vec::new();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", compat];
        let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
        for (mode, refs) in [
            ("refs", &["-fkiln-written-refs"][..]),
            ("keys", &["-fkiln-written-refs", "-fkiln-written-ref-keys"][..]),
            ("off", &[][..]),
        ] {
            let pcm = format!("mo-{mode}.pcm");
            let made = kiln(
                &dir,
                &[
                    &base[..],
                    refs,
                    &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", "mo.cppm"],
                    &["-o", &pcm],
                ]
                .concat(),
            );
            assert_eq!(made.code, 0, "{name} {compat} {mode}: {}", made.stderr);
            assert!(
                made.stderr.contains("with a declaration image of "),
                "{name} {compat} {mode}: no image:\n{}",
                made.stderr
            );
            let file = format!("-fmodule-file=mo={pcm}");
            let used = if mode == "off" { &["-fsyntax-only"][..] } else { &dump[..] };
            let keys = if mode == "keys" { &["-fkiln-written-ref-keys"][..] } else { &[][..] };
            let image = kiln(
                &dir,
                &[&base[..], keys, used, &["-v", "-fkiln-bmi-image", &file, "ui.cpp"]].concat(),
            );
            assert_eq!(image.code, 0, "{name} {compat} {mode}: image import:\n{}", image.stderr);
            assert!(
                image.stderr.contains("imported 'mo' from its declaration image"),
                "{name} {compat} {mode}: not imported from the image:\n{}",
                image.stderr
            );
            if mode == "off" {
                continue;
            }
            let replay = kiln(
                &dir,
                &[&base[..], keys, used, &["-fmodule-file=mo=mo.cppm", "ui.cpp"]].concat(),
            );
            assert_eq!(replay.code, 0, "{name} {compat} {mode}: replay:\n{}", replay.stderr);
            assert_eq!(
                image.stdout, replay.stdout,
                "{name} {compat} {mode}: image and replay dumps differ"
            );
            dumps.push(image.stdout);
        }
    }
    dumps
}

/// The brief's unit: a static member function of `G<int>`, which the
/// interface instantiates by naming `G<int>::touch`.
#[test]
fn static_member() {
    image_matches_replay(
        "static",
        "export module mo;\n\
         export template <class X> struct G { static int g(int q = 0) { return q; } static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::g() + module_use(); }\n",
    );
}

#[test]
fn non_static_member() {
    image_matches_replay(
        "nonstatic",
        "export module mo;\n\
         export template <class X> struct G { int g(int q = 0) { return q; } static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { G<int> a; return a.g() + module_use(); }\n",
    );
}

/// A default constructor through a defaulted parameter, and a class
/// template argument deduction guide built from a constructor while the
/// image is read (`G g0(1, 2);` in the interface).
#[test]
fn constructors_and_guides() {
    image_matches_replay(
        "ctor",
        "export module mo;\n\
         export template <class X> struct G { int v; G(int q = 3) : v(q) {} static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { G<int> a; return a.v + module_use(); }\n",
    );
    image_matches_replay(
        "guide",
        "export module mo;\n\
         export template <class X> struct G { X v; G(X x, int q = 0) : v(x + q) {} };\n\
         export G g0(1, 2);\n\
         export inline int module_use() { return g0.v; }\n",
        "import mo;\nint main() { G g1(2); return g1.v + module_use(); }\n",
    );
}

#[test]
fn constructor_template() {
    image_matches_replay(
        "ctortempl",
        "export module mo;\n\
         export template <class X> struct G { int v; template <class U> G(U u, int q = 0) : v((int)u + q) {} static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { G<int> a(1L); return a.v + module_use(); }\n",
    );
}

#[test]
fn operators() {
    image_matches_replay(
        "operator",
        "export module mo;\n\
         export template <class X> struct G {\n\
           int operator()(int q = 0) const { return q; }\n\
           int operator()(int a, int q = 4) const { return a + q; }\n\
           static constexpr int touch = 0;\n\
         };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { G<int> a; return a() + a(1, 2) + a.operator()() + module_use(); }\n",
    );
}

/// A member template's function default, and one of a member template
/// whose own template parameter has a default.
#[test]
fn member_templates() {
    image_matches_replay(
        "membertempl",
        "export module mo;\n\
         export template <class X> struct G {\n\
           template <class U> static int h(U u, int q = sizeof(X)) { return q + (int)u; }\n\
           template <class U = X> static int k(int q = 0) { return q; }\n\
           static constexpr int touch = 0;\n\
         };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::h(1) + G<int>::k() + module_use(); }\n",
    );
}

/// Defaults on the in-class declarations of members defined out of line.
#[test]
fn out_of_line_definitions() {
    image_matches_replay(
        "outofline",
        "export module mo;\n\
         export template <class X> struct G { static int g(int q = 0); int m(int q = 1); static constexpr int touch = 0; };\n\
         template <class X> int G<X>::g(int q) { return q; }\n\
         template <class X> int G<X>::m(int q) { return q; }\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { G<int> a; return G<int>::g() + a.m() + module_use(); }\n",
    );
}

/// A nested class of the specialization, completed while the image is
/// read (`sizeof(G<int>::N)`), and a member of a base specialization.
#[test]
fn nested_class_and_base() {
    image_matches_replay(
        "nested",
        "export module mo;\n\
         export template <class X> struct G {\n\
           struct N { static int n(int q = 0) { return q; } int v; };\n\
           static constexpr int touch = 0;\n\
         };\n\
         export inline int module_use() { return G<int>::touch + (int)sizeof(G<int>::N); }\n",
        "import mo;\nint main() { return G<int>::N::n() + module_use(); }\n",
    );
    image_matches_replay(
        "base",
        "export module mo;\n\
         export template <class X> struct B { static int b(int q = 5) { return q; } };\n\
         export template <class X> struct G : B<X> { static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::b() + module_use(); }\n",
    );
}

/// The brief's second form: an overload set's specialization as the
/// default (`= m<X>`). The importer's dump has the `spec=G<int>::g` row
/// of its instantiation, as replay's does.
#[test]
fn overload_set_default() {
    let dumps = image_matches_replay(
        "ovlset",
        "export module mo;\n\
         template <class X> int m(X) { return 0; }\n\
         template <class X> int m(X, X) { return 1; }\n\
         export template <class X> struct G { static int g(int (*q)(X) = m<X>) { return q(X()); } static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::g() + module_use(); }\n",
    );
    assert_eq!(dumps.len(), 4);
    for d in dumps {
        assert!(d.contains("-> m<int>@mo.cppm:2:24 found=m@mo.cppm:2:24 spec=G<int>::g@"), "{d}");
    }
}

/// Defaults that depend on the template argument, one holding a lambda,
/// and a default after a class parameter pack's expansion.
#[test]
fn dependent_lambda_and_pack_defaults() {
    image_matches_replay(
        "dependent",
        "export module mo;\n\
         export template <class X> struct G { static int g(int q = sizeof(X), X x = X()) { return q + (int)x; } static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::g() + G<int>::g(1) + module_use(); }\n",
    );
    image_matches_replay(
        "lambda",
        "export module mo;\n\
         export template <class X> struct G { static int g(int q = [] { return (int)sizeof(X); }()) { return q; } static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::g() + module_use(); }\n",
    );
    image_matches_replay(
        "pack",
        "export module mo;\n\
         export template <class... Xs> struct G { static int g(Xs..., int q = 0) { return q; } static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int, long>::touch; }\n",
        "import mo;\nint main() { return G<int, long>::g(1, 2) + module_use(); }\n",
    );
}

/// An explicit specialization's own default beside the primary
/// template's specialization the interface instantiates.
#[test]
fn explicit_specialization() {
    image_matches_replay(
        "explicit",
        "export module mo;\n\
         export template <class X> struct G { static int g(int q = 0) { return q; } static constexpr int touch = 0; };\n\
         template <> struct G<long> { static int g(int q = 1) { return q; } static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<long>::touch + G<int>::touch; }\n",
        "import mo;\nint main() { return G<long>::g() + G<int>::g() + module_use(); }\n",
    );
}
