//! WP-5042: the token-less rows of the implicit conversions in a template
//! the module interface instantiated are the replay's after its
//! declaration image ([temp.inst], [conv], [module.import];
//! spec/ast.md §18.15, spec/modules.md §11.11 "Written references
//! (WP-1934)", its token-less rows).
//!
//! A conversion the template's definition builds whatever its arguments
//! (`static constexpr int touch = sizeof(X);`) has one row, of the
//! pattern: an instantiation finds that row and records none of its own.
//! The importer makes the interface's specializations again while it
//! reads the image (a static data member's initializer, a variable
//! template's, a function template specialization's default argument),
//! before it appends the unit's rows, the pattern's among them: each of
//! those conversions then had an extra row of the specialization
//! (`spec=G<int>::touch how=builtin`). For each form, at
//! `-fclang-compat=19` and `22`, the unit importing the image must give
//! the written-reference dump (with and without substitution keys) of
//! the unit replaying the module's source, and be accepted from an image
//! made without the table.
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

const MAIN: &str = "import mo;\nint main() { return module_use(); }\n";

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

/// The token-less rows of `dump` at `at` (`mo.cppm:2:67`).
fn token_less_at<'a>(dump: &'a str, at: &str) -> Vec<&'a str> {
    let at = format!("token-less  {at} ");
    dump.lines().filter(|l| l.starts_with(&at)).collect()
}

/// The brief's unit: `size_t` to `int` in a static data member's
/// initializer, the member of `G<int>` the interface names.
#[test]
fn static_member_initializer() {
    let dumps = image_matches_replay(
        "smem",
        "export module mo;\n\
         export template <class X> struct G { static constexpr int touch = sizeof(X); };\n\
         export inline int module_use() { return G<int>::touch - 4; }\n",
        MAIN,
    );
    for d in &dumps {
        let rows = token_less_at(d, "mo.cppm:2:67");
        assert_eq!(rows.len(), 1, "one row, of the pattern:\n{d}");
        assert!(!rows[0].contains(" spec="), "a pattern row:\n{d}");
    }
}

/// The WP-1350 path: a function template specialization's default
/// argument, instantiated again after the image's bodies.
#[test]
fn function_template_default_argument() {
    let dumps = image_matches_replay(
        "fdef",
        "export module mo;\n\
         export template <class X> int f(X x, int q = sizeof(X)) { return q; }\n\
         export inline int module_use() { return f<int>(1) - 4; }\n",
        MAIN,
    );
    for d in &dumps {
        let rows = token_less_at(d, "mo.cppm:2:46");
        assert_eq!(rows.len(), 1, "one row, of the pattern:\n{d}");
        assert!(!rows[0].contains(" spec="), "a pattern row:\n{d}");
    }
}

/// The sibling conversions in default arguments: integral (`int` to
/// `long`), boolean, unscoped enumeration to `int`, null pointer, and
/// floating-integral.
#[test]
fn default_argument_conversions() {
    image_matches_replay(
        "fdefs",
        "export module mo;\n\
         export enum E { A = 1 };\n\
         export template <class X> int f(X x, long q = 1, bool b = 2, int e = A, const void* p = 0, double d = sizeof(X)) { return q + b + e + (p ? 1 : 0) + (int)d - 7; }\n\
         export inline int module_use() { return f<int>(1); }\n",
        MAIN,
    );
}

/// The sibling conversions in static data members' initializers:
/// integral promotion, boolean, enumeration to `int`, `int` to `long`,
/// and array-to-pointer and pointer conversions.
#[test]
fn static_member_conversions() {
    image_matches_replay(
        "promo",
        "export module mo;\n\
         export template <class X> struct G { static constexpr short s = 1; static constexpr int touch = s + sizeof(X); };\n\
         export inline int module_use() { return G<int>::touch - 5; }\n",
        MAIN,
    );
    image_matches_replay(
        "bool",
        "export module mo;\n\
         export template <class X> struct G { static constexpr bool touch = sizeof(X); };\n\
         export inline int module_use() { return G<int>::touch ? 0 : 1; }\n",
        MAIN,
    );
    image_matches_replay(
        "enum",
        "export module mo;\n\
         export enum E { A = 1 };\n\
         export template <class X> struct G { static constexpr int touch = A + (int)sizeof(X); };\n\
         export inline int module_use() { return G<int>::touch - 5; }\n",
        MAIN,
    );
    image_matches_replay(
        "long",
        "export module mo;\n\
         export template <class X> struct G { static constexpr long touch = 4; static constexpr int t2 = sizeof(X); };\n\
         export inline int module_use() { return G<int>::touch - G<int>::t2; }\n",
        MAIN,
    );
    image_matches_replay(
        "ptr",
        "export module mo;\n\
         export int gv = 0;\n\
         export const char text[] = \"t\";\n\
         export template <class X> struct G { static constexpr const void* touch = &gv; static constexpr const char* s = text; static constexpr int t = sizeof(X); };\n\
         export inline int module_use() { return G<int>::touch && G<int>::s ? G<int>::t - 4 : 1; }\n",
        MAIN,
    );
}

/// A variable template's specializations, and a base class
/// specialization's member named through the derived specialization.
#[test]
fn variable_templates_and_bases() {
    image_matches_replay(
        "vt",
        "export module mo;\n\
         export template <class X> constexpr int vt = sizeof(X);\n\
         export template <class X> constexpr bool vb = sizeof(X);\n\
         export inline int module_use() { return vt<int> - 4 + vb<int> - 1; }\n",
        MAIN,
    );
    image_matches_replay(
        "base",
        "export module mo;\n\
         export template <class X> struct B { static constexpr long touch = sizeof(X); };\n\
         export template <class X> struct G : B<X> { };\n\
         export inline int module_use() { return G<int>::touch - 4; }\n",
        MAIN,
    );
}

/// An explicit instantiation definition in the interface.
#[test]
fn explicit_instantiation() {
    image_matches_replay(
        "explinst",
        "export module mo;\n\
         export template <class X> struct G { static constexpr bool b = sizeof(X); int get() { long l = 1; return l; } };\n\
         template struct G<int>;\n\
         export inline int module_use() { return G<int>::b - 1; }\n",
        MAIN,
    );
}

/// The importer names the interface's specializations again and new
/// ones: its own rows are kept or skipped as replay's are.
#[test]
fn importer_uses_the_specializations() {
    image_matches_replay(
        "uses",
        "export module mo;\n\
         export template <class X> int f(X x, int q = sizeof(X)) { return q; }\n\
         export template <class X> struct G { static constexpr int touch = sizeof(X); };\n\
         export inline int module_use() { return f<int>(1) - G<int>::touch; }\n",
        "import mo;\n\
         int main() { return module_use() + f<int>(2) - G<int>::touch + G<long>::touch - 8 + f<long>(1) - 8; }\n",
    );
}

/// Conversions that depend on the template's arguments have rows of the
/// specialization only, carried by the image; and the forms whose
/// instantiation the importer does not make again while it reads the
/// image (function bodies, constructor initializers, derived-to-base,
/// lambdas) were already the replay's.
#[test]
fn dependent_conversions_and_bodies() {
    image_matches_replay(
        "dep",
        "export module mo;\n\
         export template <class X> struct G { static constexpr long touch = X(4); static constexpr bool b = X(1); };\n\
         export template <class X> int f(X x, long q = X(4), bool b = X(1)) { return q + b - 5; }\n\
         export template <class X> constexpr long vt = X(4);\n\
         export inline int module_use() { return G<int>::touch - 4 + G<int>::b - 1 + f<int>(1) + vt<int> - 4; }\n",
        MAIN,
    );
    image_matches_replay(
        "bodies",
        "export module mo;\n\
         export enum E { A = 1 };\n\
         export struct B { int x = 0; };\n\
         export template <class X> struct G : B {\n\
           long m; bool c;\n\
           G() : m(1), c(sizeof(X)) {}\n\
           int get() { long l = 1; bool b = l; int e = A; const void* p = &l; short s = 2; int i = s; B* bp = this; return l + b + e + i + (p ? 0 : 1) + bp->x + sizeof(X) - 9; }\n\
         };\n\
         export template <class X> int h(X) { auto l = [](long a) -> int { bool b = a; return b; }; int* np = 0; return l(1) + (np ? 1 : 0) + sizeof(X) - 5; }\n\
         export inline int module_use() { G<int> g; return g.get() + g.m - 1 + g.c - 1 + h(1); }\n",
        MAIN,
    );
}
