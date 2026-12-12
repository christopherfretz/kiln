//! WP-5044: the written references of the specializations the module
//! interface instantiated from an initializer or a default argument,
//! nested in another specialization, are the replay's after its
//! declaration image ([temp.inst], [module.import]; spec/ast.md §18.9.4,
//! spec/modules.md §11.11 "Written references (WP-1934)").
//!
//! A specialization the image does not carry has its rows made again by
//! the importer when it instantiates it. The importer makes the
//! interface's specializations again while it reads the image (a
//! variable template's initializer, a static data member's, a function
//! template specialization's default argument), and that used to happen
//! before it appended the unit's rows and pattern nodes: the nested
//! specializations those instantiations reached (`vt<int>` from
//! `vt2<int>`'s `vt<X> + vt<X*>`) found no pattern node, so their rows
//! were lost, and an operator of the carried one (`+`) gave an extra
//! `spec-miss ... frame=instantiation`. For each form, at
//! `-fclang-compat=19` and `22`, with and without substitution keys, the
//! unit importing the image must give the written-reference dump of the
//! unit replaying the module's source, with no `spec-miss`; a form the
//! image does not carry is declined with a named reason.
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

const T: &str = "export module mo;\n\
                 export template <class X> struct T { using type = X; };\n";

/// What a dump is compared on.
#[derive(Clone, Copy, PartialEq)]
enum Compare {
    /// The whole dump.
    All,
    /// Without the substitution keys and the note of the keys the image
    /// left out: a key whose rows name a specialization the image does
    /// not carry is left out, and the importer makes no key while it
    /// reads the image (spec/ast.md §18.14.5; declared, not lost).
    WithoutKeys,
}

fn without_keys(dump: &str) -> Vec<&str> {
    dump.lines()
        .filter(|l| {
            !l.starts_with("keys  ")
                && !l.contains(" key=")
                && !l.starts_with("unrecorded  module mo keys left out")
        })
        .collect()
}

/// Builds module `mo` (`unit`, prefixed by [`T`]) into a declaration
/// image and compiles `main` against it and against a replay of the
/// source, at both clang-compat levels, with and without keys; returns
/// the image import's dumps (`keys` compared as `keys`).
fn image_matches_replay(name: &str, unit: &str, main: &str, keys: Compare) -> Vec<String> {
    let dir = scratch(name);
    std::fs::write(dir.join("mo.cppm"), format!("{T}{unit}")).unwrap();
    std::fs::write(dir.join("ui.cpp"), main).unwrap();
    let mut dumps = Vec::new();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", compat];
        let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
        for (mode, refs) in [
            ("refs", &["-fkiln-written-refs"][..]),
            ("keys", &["-fkiln-written-refs", "-fkiln-written-ref-keys"][..]),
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
            let key = if mode == "keys" { &["-fkiln-written-ref-keys"][..] } else { &[][..] };
            let image = kiln(
                &dir,
                &[&base[..], key, &dump[..], &["-v", "-fkiln-bmi-image", &file, "ui.cpp"]].concat(),
            );
            assert_eq!(image.code, 0, "{name} {compat} {mode}: image import:\n{}", image.stderr);
            assert!(
                image.stderr.contains("imported 'mo' from its declaration image"),
                "{name} {compat} {mode}: not imported from the image:\n{}",
                image.stderr
            );
            let replay = kiln(
                &dir,
                &[&base[..], key, &dump[..], &["-fmodule-file=mo=mo.cppm", "ui.cpp"]].concat(),
            );
            assert_eq!(replay.code, 0, "{name} {compat} {mode}: replay:\n{}", replay.stderr);
            assert!(
                !image.stdout.contains("spec-miss"),
                "{name} {compat} {mode}: a miss of the image path:\n{}",
                image.stdout
            );
            if mode == "keys" && keys == Compare::WithoutKeys {
                assert_eq!(
                    without_keys(&image.stdout),
                    without_keys(&replay.stdout),
                    "{name} {compat} {mode}: image and replay dumps differ"
                );
            } else {
                assert_eq!(
                    image.stdout, replay.stdout,
                    "{name} {compat} {mode}: image and replay dumps differ"
                );
            }
            dumps.push(image.stdout);
        }
    }
    dumps
}

/// The rows of `dump` at `range` (`mo.cppm:3:68-3:72`).
fn rows_at<'a>(dump: &'a str, range: &str) -> Vec<&'a str> {
    let at = format!("{range}  ");
    dump.lines().filter(|l| l.starts_with(&at)).collect()
}

/// The brief's unit: `vt2<int>`'s initializer names `vt<int>` and
/// `vt<int *>`, whose initializers name `T<int>::type` and
/// `T<int *>::type`.
#[test]
fn variable_template_in_initializer() {
    let dumps = image_matches_replay(
        "vt2",
        "export template <class X> constexpr int vt = sizeof(typename T<X>::type);\n\
         export template <class X> constexpr int vt2 = vt<X> + vt<X*>;\n\
         export inline int module_use() { return vt2<int> - 12; }\n",
        MAIN,
        Compare::All,
    );
    for d in &dumps {
        let rows = rows_at(d, "mo.cppm:3:68-3:72");
        assert!(rows.iter().any(|r| r.contains("spec=vt<int>@")), "vt<int>'s row:\n{d}");
        assert!(rows.iter().any(|r| r.contains("spec=vt<int *>@")), "vt<int *>'s row:\n{d}");
    }
}

/// One level (the interface names `vt<int>` itself) and three
/// (`vt3<int>` names `vt2<int>` and `vt2<const int>`).
#[test]
fn variable_template_levels() {
    image_matches_replay(
        "vt1",
        "export template <class X> constexpr int vt = sizeof(typename T<X>::type);\n\
         export inline int module_use() { return vt<int> - 4; }\n",
        MAIN,
        Compare::All,
    );
    image_matches_replay(
        "vt3",
        "export template <class X> constexpr int vt = sizeof(typename T<X>::type);\n\
         export template <class X> constexpr int vt2 = vt<X> + vt<X*>;\n\
         export template <class X> constexpr int vt3 = vt2<X> + vt2<const X>;\n\
         export inline int module_use() { return vt3<int> - 24; }\n",
        MAIN,
        Compare::All,
    );
}

/// The brief's second unit: a static data member named in a variable
/// template's initializer and in a function template's default argument.
#[test]
fn static_member_in_initializer_and_default_argument() {
    let dumps = image_matches_replay(
        "touch",
        "export template<class X> struct G { static constexpr int touch = sizeof(X); };\n\
         export template<class X> constexpr bool vb = G<X>::touch;\n\
         export template<class X> int f(X x, int q = G<X>::touch) { return q + (int)x; }\n\
         export inline int module_use() { return vb<long> + f<int>(1) + vb<int>; }\n",
        MAIN,
        Compare::All,
    );
    // The dumps alternate without and with substitution keys.
    for (i, d) in dumps.iter().enumerate() {
        let rows = rows_at(d, "mo.cppm:4:52-4:57");
        let plain = rows.iter().filter(|r| !r.contains(" key=")).count();
        assert_eq!(plain, 3, "the pattern's and two:\n{d}");
        // With keys, each `VarInit` key of `vb` has its row too: rule R4
        // proves `G<X>::touch` over `vb`'s own parameter.
        let keyed = i % 2 == 1;
        assert_eq!(rows.len() - plain, if keyed { 2 } else { 0 }, "the keys' rows:\n{d}");
        for x in ["int", "long"].iter().filter(|_| keyed) {
            let key = format!("G<{x}>::touch@mo.cppm:3:58 key=var-init:vb@mo.cppm:4:41<{x}>");
            assert!(rows.iter().any(|r| r.ends_with(&key)), "vb<{x}>'s key row:\n{d}");
        }
        assert_eq!(rows_at(d, "mo.cppm:5:51-5:56").len(), 2, "the pattern's and f<int>'s:\n{d}");
    }
}

/// Default arguments that name a variable template two levels deep, and
/// a function template specialization whose default argument calls one
/// with its own default argument.
#[test]
fn default_arguments() {
    image_matches_replay(
        "darg",
        "export template <class X> constexpr int vt = sizeof(typename T<X>::type);\n\
         export template <class X> constexpr int vt2 = vt<X> + vt<X*>;\n\
         export template <class X> int f(X x, int q = vt2<X>) { return q + (int)x; }\n\
         export inline int module_use() { return f<int>(1) - 13; }\n",
        MAIN,
        Compare::All,
    );
    image_matches_replay(
        "dargcall",
        "export template <class X> constexpr int vt = sizeof(typename T<X>::type);\n\
         export template <class X> int h(int q = vt<X>) { return q; }\n\
         export template <class X> int f(X x, int q = vt<X*>) { return q + h<X>() + (int)x; }\n\
         export inline int module_use() { return f<int>(1) - 13; }\n",
        MAIN,
        Compare::All,
    );
}

/// Calls in an initializer: a function template, a static member
/// function, and a member variable template named through a dependent
/// qualifier.
#[test]
fn calls_and_member_templates_in_initializer() {
    image_matches_replay(
        "fcall",
        "export template <class X> constexpr int g() { return sizeof(typename T<X>::type); }\n\
         export template <class X> constexpr int vf = g<X>() + g<X*>();\n\
         export inline int module_use() { return vf<int> - 12; }\n",
        MAIN,
        Compare::All,
    );
    image_matches_replay(
        "memcall",
        "export template <class X> struct M { static constexpr int get() { return sizeof(typename T<X>::type); } };\n\
         export template <class X> constexpr int vm = M<X>::get() + M<X*>::get();\n\
         export inline int module_use() { return vm<int> - 12; }\n",
        MAIN,
        Compare::All,
    );
    image_matches_replay(
        "memvt",
        "export template <class X> struct U { template <class Y> static constexpr int w = sizeof(typename T<Y>::type); };\n\
         export template <class X> constexpr int vt2 = U<X>::template w<X> + U<X*>::template w<X*>;\n\
         export inline int module_use() { return vt2<int> - 12; }\n",
        MAIN,
        Compare::All,
    );
}

/// Dependent designators in a nested specialization's initializer: their
/// rows were skipped while the image was read (spec/ast.md §18.9.4).
#[test]
fn designators_in_initializer() {
    let dumps = image_matches_replay(
        "desig",
        "export template <class X> struct P { X a; X b; };\n\
         export template <class X> constexpr int vd = P<X>{.a = 1, .b = 2}.b;\n\
         export template <class X> constexpr int vd2 = vd<X> + vd<long>;\n\
         export inline int module_use() { return vd2<int> - 4; }\n",
        MAIN,
        Compare::All,
    );
    for d in &dumps {
        assert_eq!(rows_at(d, "mo.cppm:4:52-4:53").len(), 3, "the pattern's and two:\n{d}");
    }
}

/// Alias templates in an initializer and a default argument: the rows
/// are the replay's; the alias keys the image leaves out are declared.
#[test]
fn alias_templates() {
    image_matches_replay(
        "aliasvt",
        "export template <class X> using AT = typename T<X>::type;\n\
         export template <class X> constexpr int vt = sizeof(AT<X>);\n\
         export template <class X> constexpr int vt2 = vt<X> + vt<X*>;\n\
         export inline int module_use() { return vt2<int> - 12; }\n",
        MAIN,
        Compare::WithoutKeys,
    );
    image_matches_replay(
        "aliasdarg",
        "export template <class X> using AT = typename T<X>::type;\n\
         export template <class X> constexpr int vt = sizeof(AT<X>);\n\
         export template <class X> int f(X x, int q = vt<X> + (int)sizeof(AT<X>)) { return q + (int)x; }\n\
         export inline int module_use() { return f<int>(1) - 9; }\n",
        MAIN,
        Compare::WithoutKeys,
    );
}

/// Static data members and default member initializers of class
/// templates that name a nested specialization: the unit makes no image,
/// for a named reason, and the module is replayed.
#[test]
fn class_member_initializers_decline() {
    for (name, unit, reason) in [
        (
            "sdm",
            "export template <class X> struct A { static constexpr int v = sizeof(typename T<X>::type); };\n\
             export template <class X> struct B { static constexpr int w = A<X>::v + A<X*>::v; };\n\
             export inline int module_use() { return B<int>::w - 12; }\n",
            "a dependent written name outside the image's bodies",
        ),
        (
            "dmi",
            "export template <class X> constexpr int vt = sizeof(typename T<X>::type);\n\
             export template <class X> struct S { int m = vt<X>; };\n\
             export inline int module_use() { S<int> s; return s.m - 4; }\n",
            "a specialization of a class template with a bit-field or a default member initializer",
        ),
    ] {
        let dir = scratch(name);
        std::fs::write(dir.join("mo.cppm"), format!("{T}{unit}")).unwrap();
        let made = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-written-refs",
                "-v",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "mo.cppm",
                "-o",
                "mo.pcm",
            ],
        );
        assert_eq!(made.code, 0, "{name}: {}", made.stderr);
        assert!(
            made.stderr.contains(&format!("no declaration image: {reason})")),
            "{name}: declined with its reason:\n{}",
            made.stderr
        );
    }
}

/// WP-5050: a static data member of placeholder type with a section
/// initializer has its type deduced while the importer reads the records,
/// before the unit's rows are appended; the token-less row that
/// instantiation records (`spec=G<int>::k`) is one the pattern's row
/// shadows, so it is dropped as replay never records it (WP-5042).
#[test]
fn placeholder_section_initializer_in_record_window() {
    image_matches_replay(
        "placeholder-section-init",
        "export template <class X> struct G { static constexpr auto k = sizeof(X) + 1; using K = decltype(k); };\n\
         export inline int module_use() { typename G<int>::K kk = G<int>::k; return (int)kk - 5; }\n",
        "import mo;\nint main() { return module_use(); }\n",
        Compare::All,
    );
}
