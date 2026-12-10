//! WP-5041: a static data member of a class template whose initializer is
//! a lambda-expression, in a specialization the module interface
//! instantiates, survives the module's declaration image
//! ([expr.prim.lambda], [expr.prim.lambda.closure],
//! [dcl.spec.auto.general], [class.static.data], [temp.inst],
//! [module.interface]; spec/modules.md §11.11 "Forms carried by
//! WP-5041").
//!
//! The importer instantiates such a specialization with its record,
//! before the image's bodies bring the pattern's initializer (a lambda is
//! never an expression section). A member with a placeholder type
//! (`static constexpr auto lam = [](auto x) { .. };`) was then invalid,
//! so the importer's `G<int>::lam` named nothing (an `(unresolved)` row,
//! and a crash when the unit was compiled). For each form, at
//! `-fclang-compat=19` and `22`, the unit importing the image must
//! compile as the unit replaying the module's source does: accepted, with
//! the same written-reference dump (with and without substitution keys),
//! and accepted from an image made without the table. The forms an image
//! still declines say why in the `-v` note.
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

/// Builds module `mo` (`unit`) and compiles `main` against it and against
/// a replay of the source, at both clang-compat levels. With `declined`,
/// the module file carries no image and its `-v` note gives that reason;
/// otherwise the import is from the image. Returns the importer's dumps.
fn check(name: &str, unit: &str, main: &str, declined: Option<&str>) -> Vec<String> {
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
            match declined {
                None => assert!(
                    made.stderr.contains("with a declaration image of "),
                    "{name} {compat} {mode}: no image:\n{}",
                    made.stderr
                ),
                Some(why) => assert!(
                    made.stderr.contains(&format!("(no declaration image: {why})")),
                    "{name} {compat} {mode}: not declined as {why:?}:\n{}",
                    made.stderr
                ),
            }
            let file = format!("-fmodule-file=mo={pcm}");
            let used = if mode == "off" { &["-fsyntax-only"][..] } else { &dump[..] };
            let keys = if mode == "keys" { &["-fkiln-written-ref-keys"][..] } else { &[][..] };
            let image = kiln(
                &dir,
                &[&base[..], keys, used, &["-v", "-fkiln-bmi-image", &file, "ui.cpp"]].concat(),
            );
            assert_eq!(image.code, 0, "{name} {compat} {mode}: image import:\n{}", image.stderr);
            assert_eq!(
                image.stderr.contains("imported 'mo' from its declaration image"),
                declined.is_none(),
                "{name} {compat} {mode}: image import as expected:\n{}",
                image.stderr
            );
            if mode == "off" {
                continue;
            }
            assert!(
                !image.stdout.contains("(unresolved)"),
                "{name} {compat} {mode}:\n{}",
                image.stdout
            );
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

fn image_matches_replay(name: &str, unit: &str, main: &str) -> Vec<String> {
    check(name, unit, main, None)
}

/// The brief's unit: a generic lambda in `G<int>::lam`, which the
/// interface instantiates by naming `G<int>::touch`. The importer resolves
/// the member and its call operator's specialization, as replay does.
#[test]
fn generic_lambda_member() {
    let dumps = image_matches_replay(
        "generic",
        "export module mo;\n\
         export template <class X> struct G { static constexpr auto lam = [](auto x) { return (int)x; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::lam(1) - 1 + module_use(); }\n",
    );
    assert_eq!(dumps.len(), 4);
    for d in dumps {
        assert!(d.contains("2:29-2:32  expr  'lam' -> G<int>::lam@mo.cppm:2:60 q=2:21"), "{d}");
        assert!(d.contains("'(' -> G<int>::(lambda)::operator()<int>@mo.cppm:2:66"), "{d}");
    }
}

/// A non-generic lambda, one whose parameter is the class's template
/// parameter, one converted to a written pointer type, and one naming
/// another static member of the class.
#[test]
fn non_generic_and_dependent_lambdas() {
    image_matches_replay(
        "nongeneric",
        "export module mo;\n\
         export template <class X> struct G { static constexpr auto lam = [](int x) { return x; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::lam(1) - 1 + module_use(); }\n",
    );
    image_matches_replay(
        "dependent",
        "export module mo;\n\
         export template <class X> struct G { static constexpr auto lam = [](X x) { return (int)x; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::lam(1) - 1 + module_use(); }\n",
    );
    // A written type: declared with the class, its initializer set after
    // the bodies as before.
    image_matches_replay(
        "typed",
        "export module mo;\n\
         export template <class X> struct G { static constexpr int (*fp)(int) = [](int x) { return x; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::fp(1) - 1 + module_use(); }\n",
    );
    image_matches_replay(
        "member",
        "export module mo;\n\
         export template <class X> struct G { static constexpr int k = 2; static constexpr auto lam = [](auto x) { return (int)x * k; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::lam(1) - 2 + module_use(); }\n",
    );
}

/// Rows of the lambda's body the unit's instantiation of the class made
/// (a non-dependent conversion, a call naming a function template
/// specialization): carried with the image and not made again by the
/// importer, for two specializations; and the rows of a call operator
/// specialization the importer makes (spec/ast.md §18.15.1).
#[test]
fn body_rows_are_the_units() {
    image_matches_replay(
        "conversions",
        "export module mo;\n\
         export template <class X> struct G { static constexpr auto lam = [](auto x) { return (int)x + (int)sizeof(X); }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch + G<char>::touch; }\n",
        "import mo;\nint main() { return G<int>::lam(1) - G<char>::lam(4) + module_use(); }\n",
    );
    // The importer's own specialization of the call operator (`long`): its
    // token-less conversion row is held by the pattern's operator.
    let dumps = image_matches_replay(
        "argconv",
        "export module mo;\n\
         export template <class X> struct G { static constexpr auto lam = [](auto x) { return (int)x; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::lam(2L) - 2 + module_use(); }\n",
    );
    for d in dumps {
        assert!(d.contains("builtin-conversion -> (builtin) in=G::(lambda)::operator()@mo.cppm:2:66 spec=G<int>::(lambda)::operator()<long>@"), "{d}");
    }
    let dumps = image_matches_replay(
        "specrows",
        "export module mo;\n\
         export template <class T> int h(T) { return 0; }\n\
         export template <class X> struct G { static constexpr auto lam = [](int x) { return x + h(X{}); }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::lam(1) - 1 + module_use(); }\n",
    );
    for d in dumps {
        assert_eq!(d.matches("'h' -> h<int>@mo.cppm:2:31").count(), 1, "{d}");
    }
}

/// `static inline auto` (not `constexpr`) converted to a pointer to
/// function, and a class template argument deduced from the lambda
/// (`static constexpr W w{[](int x) { .. }};`, [dcl.type.class.deduct]),
/// whose importer reported "requires an initializer".
#[test]
fn inline_and_deduced_class_members() {
    image_matches_replay(
        "inline",
        "export module mo;\n\
         export template <class X> struct G { static inline auto lam = [](auto x) { return (int)x; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { int (*p)(int) = G<int>::lam; return p(1) - 1 + G<int>::lam(0) + module_use(); }\n",
    );
    image_matches_replay(
        "ctad",
        "export module mo;\n\
         export template <class F> struct W { F f; };\n\
         export template <class X> struct G { static constexpr W w{[](int x) { return x; }}; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::w.f(1) - 1 + module_use(); }\n",
    );
}

/// The member's value in a constant expression ([expr.const]) and a
/// `constexpr` copy of the closure object.
#[test]
fn constant_uses() {
    image_matches_replay(
        "constexpr",
        "export module mo;\n\
         export template <class X> struct G { static constexpr auto lam = [](auto x) { return (int)x * 2; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nstatic_assert(G<int>::lam(3) == 6);\nconstexpr auto copy = G<int>::lam;\nint main() { return copy(0) + module_use(); }\n",
    );
}

/// The siblings the brief names: a lambda in a static `constexpr`
/// variable template member, and lambdas in inline variables at namespace
/// scope (a variable and a variable template) that a member of the
/// specialization calls.
#[test]
fn sibling_forms() {
    image_matches_replay(
        "vartempl",
        "export module mo;\n\
         export template <class X> struct G { template <class Y> static constexpr auto vl = [](Y y) { return (int)y; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>::vl<long>(1) - 1 + module_use(); }\n",
    );
    image_matches_replay(
        "nsinline",
        "export module mo;\n\
         export inline constexpr auto nl = [](auto x) { return (int)x; };\n\
         export template <class X> struct G { static constexpr int touch = 0; static int call() { return nl(X{}); } };\n\
         export inline int module_use() { return G<int>::touch + G<int>::call(); }\n",
        "import mo;\nint main() { return nl(1) - 1 + G<int>::call() + module_use(); }\n",
    );
    image_matches_replay(
        "nsvartempl",
        "export module mo;\n\
         export template <class X> inline constexpr auto vt = [](auto x) { return (int)x + (int)sizeof(X); };\n\
         export template <class X> struct G { static constexpr int touch = 0; static int call() { return vt<X>(X{}); } };\n\
         export inline int module_use() { return G<int>::touch + G<int>::call() - 4; }\n",
        "import mo;\nint main() { return vt<int>(1) - 5 + G<int>::call() - 4 + module_use(); }\n",
    );
}

/// Forms the image declines, with the reason named (the importer replays
/// the unit): a lambda in a default member initializer of a specialization
/// the interface completes, and a closure the interface's own body names.
#[test]
fn declined_forms() {
    check(
        "nsdmi",
        "export module mo;\n\
         export template <class X> struct G { int v = [](int x) { return x; }(0); static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nint main() { return G<int>{}.v + module_use(); }\n",
        Some(
            "a specialization of a class template with a bit-field or a default member initializer",
        ),
    );
    check(
        "unitcall",
        "export module mo;\n\
         export template <class X> struct G { static constexpr auto lam = [](auto x) { return (int)x; }; };\n\
         export inline int module_use() { return G<int>::lam(0); }\n",
        "import mo;\nint main() { return G<int>::lam(1) - 1 + module_use(); }\n",
        Some("a closure or local class named before its context is recorded"),
    );
}
