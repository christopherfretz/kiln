//! WP-5041: static data members of class template specializations whose
//! initializer a declaration image carries in its bodies ([class.static.data],
//! [temp.inst]/3, [expr.prim.lambda], [module.import]; spec/modules.md §11.11,
//! spec/ast.md §18.10.2; docs/design/wp-5041-image-static-member-inits.md §4).
//!
//! The image's importer completes the unit's class specializations while it
//! reads the records, before the bodies bring a pattern member's initializer
//! that is not an expression section (a lambda never is one). A member of
//! placeholder type then cannot be declared (`(unresolved)` rows, internal
//! errors, a wrong `enum { e = lam(3) }`), and an initializer the unit
//! instantiated or named is instantiated again before the unit's written
//! references are in (rows lost, extra, or keyed to the member instead of
//! the class). Such a unit makes no image, for a named reason, and is
//! replayed. For every shape, at `-fclang-compat=19` and `22`, with written
//! references on, with keys and off: `-v` at `--precompile` gives the
//! decision, the importer accepts with `KILN_VERIFY_WRITTEN_REFS=1`, and its
//! written-reference dump is the replay's, byte for byte.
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
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr,
    }
}

/// The reason of this rule (spec/modules.md §11.11).
const REASON: &str = "a specialization of a class template with an instantiated static data member initializer the image carries in its bodies";

const MAIN: &str = "import mo;\nint main() { return module_use(); }\n";

/// A generic lambda member.
const LAM: &str = "static constexpr auto lam = [](auto x) { return (int)x; };";

/// What `--precompile -v` decides.
#[derive(Clone, Copy, Debug)]
enum Decision {
    /// Declined with [`REASON`].
    D,
    /// Carried: the unit has a declaration image.
    C,
    /// Declined with another, existing reason.
    Other(&'static str),
}

/// Builds module `mo` (`unit`) and compiles `main` against it and against
/// a replay of its source, at both clang-compat levels, with written
/// references on, with keys and off; checks the decision, that the
/// importer accepts, and that its dump is the replay's.
fn row(name: &str, unit: &str, main: &str, want: Decision) {
    let dir = scratch(name);
    std::fs::write(dir.join("mo.cppm"), format!("export module mo;\n{unit}")).unwrap();
    std::fs::write(dir.join("ui.cpp"), main).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let base = ["-std=c++20", compat];
        for (mode, refs, dump) in [
            ("refs", &["-fkiln-written-refs"][..], &["-fkiln-dump-written-refs"][..]),
            (
                "keys",
                &["-fkiln-written-refs", "-fkiln-written-ref-keys"][..],
                &["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"][..],
            ),
            ("off", &[][..], &[][..]),
        ] {
            let at = format!("{name} {compat} {mode}");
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
            assert_eq!(made.code, 0, "{at}: {}", made.stderr);
            let imaged = made.stderr.contains("with a declaration image of ");
            match want {
                Decision::C => assert!(imaged, "{at}: no image:\n{}", made.stderr),
                Decision::D => assert!(
                    made.stderr.contains(&format!("no declaration image: {REASON})")),
                    "{at}: not declined with this rule's reason:\n{}",
                    made.stderr
                ),
                Decision::Other(why) => assert!(
                    made.stderr.contains(&format!("no declaration image: {why})")),
                    "{at}: not declined with `{why}`:\n{}",
                    made.stderr
                ),
            }
            let file = format!("-fmodule-file=mo={pcm}");
            let only = &["-fsyntax-only"][..];
            let image = kiln(
                &dir,
                &[&base[..], dump, only, &["-v", "-fkiln-bmi-image", &file, "ui.cpp"]].concat(),
            );
            assert_eq!(image.code, 0, "{at}: image import:\n{}", image.stderr);
            if imaged {
                assert!(
                    image.stderr.contains("imported 'mo' from its declaration image"),
                    "{at}: not imported from the image:\n{}",
                    image.stderr
                );
            }
            let replay = kiln(
                &dir,
                &[&base[..], dump, only, &["-fmodule-file=mo=mo.cppm", "ui.cpp"]].concat(),
            );
            assert_eq!(replay.code, 0, "{at}: replay:\n{}", replay.stderr);
            assert!(!image.stdout.contains("spec-miss"), "{at}: a miss:\n{}", image.stdout);
            assert_eq!(image.stdout, replay.stdout, "{at}: image and replay dumps differ");
        }
    }
}

/// Row 1: a lambda member of placeholder type, generic or not, that the
/// unit's code never names: completing `G<int>` declares it.
#[test]
fn row01_unnamed_lambda_member() {
    let unit = |lam: &str| {
        format!(
            "export template <class X> struct G {{ {lam} static constexpr int touch = 0; }};\n\
             export inline int module_use() {{ return G<int>::touch; }}\n"
        )
    };
    row("r01a", &unit(LAM), MAIN, Decision::D);
    row("r01b", &unit("static constexpr auto lam = [](int x) { return x; };"), MAIN, Decision::D);
}

/// Row 2 (the first review's F1): the closure type observed in the class,
/// by an alias and by another member's type; the importer uses both.
#[test]
fn row02_closure_type_observed() {
    row(
        "r02a",
        &format!(
            "export template <class X> struct G {{ {LAM} using L = decltype(lam); static constexpr int touch = 0; }};\n\
             export inline int module_use() {{ return G<int>::touch; }}\n"
        ),
        "import mo;\nint main() { typename G<int>::L l = G<int>::lam; return l(1) - 1 + module_use(); }\n",
        Decision::D,
    );
    row(
        "r02b",
        &format!(
            "export template <class X> struct G {{ {LAM} static constexpr auto cp = lam; static constexpr int touch = 0; }};\n\
             export inline int module_use() {{ return G<int>::touch; }}\n"
        ),
        "import mo;\nint main() { auto l = G<int>::cp; return l(1) - 1 + module_use(); }\n",
        Decision::D,
    );
}

/// Row 3 (the first review's F2): a member initialized by a called
/// lambda, and one lambda calling another member's.
#[test]
fn row03_lambda_values() {
    row(
        "r03a",
        "export template <class X> struct G { static constexpr auto v = [](int x) { return x + (int)sizeof(X); }(3); static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nstatic_assert(G<int>::v == 7);\nint main() { return module_use(); }\n",
        Decision::D,
    );
    row(
        "r03b",
        "export template <class X> struct G { static constexpr auto a = [](int x) { return x; }; static constexpr auto b = [](int x) { return a(x) * 2; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        "import mo;\nstatic_assert(G<int>::b(2) == 4);\nint main() { return module_use(); }\n",
        Decision::D,
    );
}

/// Row 4: the member read in the class itself, by an enumerator (the
/// image gave `e == 0`) and by a static assertion.
#[test]
fn row04_used_in_the_class() {
    row(
        "r04a",
        &format!(
            "export template <class X> struct G {{ {LAM} enum {{ e = lam(3) }}; static constexpr int touch = 0; }};\n\
             export inline int module_use() {{ return G<int>::touch; }}\n"
        ),
        "import mo;\nstatic_assert(G<int>::e == 3);\nint main() { return module_use(); }\n",
        Decision::D,
    );
    row(
        "r04b",
        &format!(
            "export template <class X> struct G {{ {LAM} static_assert(lam(1) == 1); static constexpr int touch = 0; }};\n\
             export inline int module_use() {{ return G<int>::touch; }}\n"
        ),
        MAIN,
        Decision::D,
    );
}

/// Row 5: observed from another template (an array bound of `H<T>`) and
/// from a derived class (`G : Bs<X>`, `Bs<int>` completed as a base,
/// without a record of its own).
#[test]
fn row05_other_templates_and_bases() {
    row(
        "r05a",
        &format!(
            "export template <class X> struct G {{ {LAM} }};\n\
             export template <class T> struct H {{ int arr[G<T>::lam(2)]; }};\n\
             export inline int module_use() {{ return (int)sizeof(H<int>) - 8; }}\n"
        ),
        MAIN,
        Decision::D,
    );
    row(
        "r05b",
        &format!(
            "export template <class X> struct Bs {{ {LAM} }};\n\
             export template <class X> struct G : Bs<X> {{ static constexpr int touch = Bs<X>::lam(0); }};\n\
             export inline int module_use() {{ return G<int>::touch; }}\n"
        ),
        MAIN,
        Decision::D,
    );
}

/// Row 6: a member of a nested class, of a partial specialization, of an
/// explicitly instantiated specialization; and (the same rule) of a
/// member class template, in a class and in a class template.
#[test]
fn row06_nested_partial_explicit() {
    row(
        "r06a",
        &format!(
            "export template <class X> struct G {{ struct N {{ {LAM} static constexpr int touch = 0; }}; }};\n\
             export inline int module_use() {{ return G<int>::N::touch; }}\n"
        ),
        MAIN,
        Decision::D,
    );
    row(
        "r06b",
        &format!(
            "export template <class X> struct G;\n\
             export template <class X> struct G<X*> {{ {LAM} static constexpr int touch = 0; }};\n\
             export inline int module_use() {{ return G<int*>::touch; }}\n"
        ),
        MAIN,
        Decision::D,
    );
    row(
        "r06c",
        &format!(
            "export template <class X> struct G {{ {LAM} static constexpr int touch = 0; }};\n\
             template struct G<int>;\n\
             export inline int module_use() {{ return G<int>::touch; }}\n"
        ),
        MAIN,
        Decision::D,
    );
    row(
        "r06d",
        &format!(
            "export struct O {{ template <class X> struct G {{ {LAM} static constexpr int touch = 0; }}; }};\n\
             export inline int module_use() {{ return O::G<int>::touch; }}\n"
        ),
        MAIN,
        Decision::D,
    );
    row(
        "r06e",
        &format!(
            "export template <class X> struct O {{ template <class Y> struct G {{ {LAM} static constexpr int touch = 0; }}; }};\n\
             export inline int module_use() {{ return O<int>::G<int>::touch; }}\n"
        ),
        MAIN,
        Decision::D,
    );
}

/// Row 7: a member whose type is deduced by class template argument
/// deduction (the importer rejected it), and a closure called only in
/// the interface's code; also `decltype(auto)`.
#[test]
fn row07_deduced_types() {
    row(
        "r07a",
        "export template <class F> struct W { F f; constexpr W(F g) : f(g) {} };\n\
         export template <class X> struct G { static constexpr W w = W([](int x) { return x; }); static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        MAIN,
        Decision::D,
    );
    row(
        "r07b",
        &format!(
            "export template <class X> struct G {{ {LAM} }};\n\
             export inline int module_use() {{ return G<int>::lam(0); }}\n"
        ),
        MAIN,
        Decision::D,
    );
    row(
        "r07c",
        "export template <class X> struct G { static constexpr decltype(auto) n = [] { return 0; }(); static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        MAIN,
        Decision::D,
    );
}

/// Row 8: a constant `int` member initialized by a called lambda: named
/// by the unit (declined), not named (carried: the importer's own use
/// instantiates it after the image is built, as after a replay), and
/// eager (`static const int`, [temp.inst]/3: the importer's row was the
/// member's, `spec=G<int>::w`, not the class's).
#[test]
fn row08_constant_member() {
    let g = "export template <class X> struct G { static constexpr int v = [](int x) { return x - 3; }(3); static constexpr int touch = 0; };\n";
    row(
        "r08a",
        &format!("{g}export inline int module_use() {{ return G<int>::v; }}\n"),
        MAIN,
        Decision::D,
    );
    row(
        "r08b",
        &format!("{g}export inline int module_use() {{ return G<int>::touch; }}\n"),
        "import mo;\nstatic_assert(G<int>::v == 0);\nint main() { return G<long>::v + module_use(); }\n",
        Decision::C,
    );
    row(
        "r08c",
        "export template <class X> struct G { static const int w = [](int x) { return x - 3; }(3); static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::touch; }\n",
        MAIN,
        Decision::D,
    );
    // Placeholder type, a called lambda (predicate (a)): the importer's
    // `operator '('` row had `spec=G<int>::k`, replay's `spec=G<int>`
    // (WP-5050 review F2; the same on WP-5044's head).
    row(
        "r08d",
        "export template <class X> struct G { static constexpr auto k = [] { return sizeof(X) + 1; }(); };\n\
         export inline int module_use() { return (int)G<int>::k - 5; }\n",
        MAIN,
        Decision::D,
    );
}

/// Row 9: a constant function pointer member converted from a lambda:
/// called, named only in `decltype` (the importer added a token-less
/// conversion row), read in an array bound of the class (the importer
/// rejected valid code), and not named (carried).
#[test]
fn row09_function_pointer_member() {
    let g = "export template <class X> struct G { static constexpr int (*fp)(int) = [](int x) { return x - 1; }; static constexpr int touch = 0; };\n";
    row(
        "r09a",
        &format!("{g}export inline int module_use() {{ return G<int>::fp(1); }}\n"),
        MAIN,
        Decision::D,
    );
    row(
        "r09b",
        &format!(
            "{g}export inline int module_use() {{ decltype(G<int>::fp) p = nullptr; return p ? 1 : 0; }}\n"
        ),
        MAIN,
        Decision::D,
    );
    row(
        "r09c",
        "export template <class X> struct G { static constexpr int (*fp)(int) = [](int x) { return x + 1; }; int arr[fp(1)]; static constexpr int touch = 0; };\n\
         export inline int module_use() { return (int)sizeof(G<int>) - 8; }\n",
        MAIN,
        Decision::D,
    );
    row(
        "r09d",
        &format!("{g}export inline int module_use() {{ return G<int>::touch; }}\n"),
        "import mo;\nint main() { return G<int>::fp(1) + module_use(); }\n",
        Decision::C,
    );
}

/// Row 10: a non-constant `static inline` member odr-used by the
/// interface is carried (its definition is queued to the end of the
/// importer's unit); the program behaves as with the replay.
#[test]
fn row10_static_inline_member() {
    let unit = "export template <class X> struct G { static inline int z = [](int x) { return x + 4; }(1); static constexpr int touch = 0; };\n\
                export inline int module_use() { return G<int>::z; }\n";
    let main = "import mo;\nint main() { return module_use() + G<int>::z - 10; }\n";
    row("r10", unit, main, Decision::C);
    let dir = scratch("r10run");
    std::fs::write(dir.join("mo.cppm"), format!("export module mo;\n{unit}")).unwrap();
    std::fs::write(dir.join("ui.cpp"), main).unwrap();
    let ok = |args: &[&str]| {
        let o = kiln(&dir, args);
        assert_eq!(o.code, 0, "{args:?}: {}", o.stderr);
        o
    };
    let made =
        ok(&["-std=c++20", "-v", "-fkiln-bmi-image", "--precompile", "mo.cppm", "-o", "mo.pcm"]);
    assert!(made.stderr.contains("with a declaration image of "), "{}", made.stderr);
    ok(&["-std=c++20", "-c", "mo.pcm", "-o", "mo.o"]);
    ok(&[
        "-std=c++20",
        "-fkiln-bmi-image",
        "-fmodule-file=mo=mo.pcm",
        "ui.cpp",
        "mo.o",
        "-o",
        "img",
    ]);
    ok(&["-std=c++20", "-fmodule-file=mo=mo.pcm", "ui.cpp", "mo.o", "-o", "rep"]);
    let img = Command::new(dir.join("img")).status().unwrap();
    let rep = Command::new(dir.join("rep")).status().unwrap();
    assert_eq!(img.code(), rep.code(), "the same exit status");
    assert_eq!(rep.code(), Some(0));
}

/// Row 11: not only lambdas: a requires-expression with parameters is
/// never a section either.
#[test]
fn row11_requires_member() {
    row(
        "r11",
        "export template <class X> struct G { static constexpr bool b = requires(X x) { x + 1; }; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::b ? 0 : 1; }\n",
        MAIN,
        Decision::D,
    );
}

/// Row 12: a pattern the unit never instantiated is carried; the importer
/// instantiates `G<int>` and calls the lambda.
#[test]
fn row12_pattern_not_instantiated() {
    row(
        "r12",
        &format!(
            "export template <class X> struct G {{ {LAM} }};\n\
             export inline int module_use() {{ return 0; }}\n"
        ),
        "import mo;\nint main() { return G<int>::lam(0) + module_use(); }\n",
        Decision::C,
    );
}

/// Row 13: a lambda in a member variable template: unused, carried; a
/// specialization used, declined by an existing rule.
#[test]
fn row13_member_variable_template() {
    let g = "export template <class X> struct G { template <class Y> static constexpr auto vl = [](Y y) { return (int)y; }; static constexpr int touch = 0; };\n";
    row(
        "r13a",
        &format!("{g}export inline int module_use() {{ return G<int>::touch; }}\n"),
        MAIN,
        Decision::C,
    );
    row(
        "r13b",
        &format!("{g}export inline int module_use() {{ return G<int>::vl<int>(0); }}\n"),
        MAIN,
        Decision::Other("a closure or local class named before its context is recorded"),
    );
}

/// Row 14: a lambda in a default member initializer and in a
/// namespace-scope variable template: existing rules.
#[test]
fn row14_existing_reasons() {
    row(
        "r14a",
        "export template <class X> struct G { int (*f)(int) = [](int x) { return x; }; };\n\
         export inline int module_use() { G<int> g; return g.f(0); }\n",
        MAIN,
        Decision::Other(
            "a specialization of a class template with a bit-field or a default member initializer",
        ),
    );
    row(
        "r14b",
        "export template <class X> inline constexpr auto vl = [](X x) { return (int)x; };\n\
         export inline int module_use() { return vl<int>(0); }\n",
        MAIN,
        Decision::Other("a variable template specialization of a placeholder type"),
    );
}

/// Row 15: a lambda member of a class that is not a template is carried.
#[test]
fn row15_non_template_class() {
    row(
        "r15",
        "export struct S { static constexpr auto lam = [](auto x) { return (int)x; }; using L = decltype(lam); };\n\
         export inline int module_use() { return S::lam(0); }\n",
        "import mo;\nint main() { S::L l = S::lam; return l(0) + module_use(); }\n",
        Decision::C,
    );
}

/// Row 16: a section initializer of placeholder type is carried; its
/// type is deduced while the records are read, and the token-less row
/// that instantiation records is one the pattern's shadows (WP-5042).
#[test]
fn row16_section_initializer() {
    row(
        "r16",
        "export template <class X> struct G { static constexpr auto k = sizeof(X) + 1; using K = decltype(k); };\n\
         export inline int module_use() { typename G<int>::K kk = G<int>::k; return (int)kk - 5; }\n",
        MAIN,
        Decision::C,
    );
}

/// Other build-time instantiations of a constant member's non-section
/// initializer: a lambda in an unevaluated operand, an out-of-line
/// definition, and the member named from a variable template, a default
/// argument, another class's member and a constexpr function template.
#[test]
fn other_build_time_instantiations() {
    row(
        "x01",
        "export template <class X> struct G { static constexpr int k = sizeof([] { return 1; }) - 1; static constexpr int touch = 0; };\n\
         export inline int module_use() { return G<int>::k; }\n",
        MAIN,
        Decision::D,
    );
    row(
        "x02",
        "export template <class X> struct G { static const int w; static constexpr int touch = 0; };\n\
         template <class X> const int G<X>::w = [](int x) { return x - 3; }(3);\n\
         export inline int module_use() { return G<int>::w; }\n",
        MAIN,
        Decision::D,
    );
    let g = "export template <class X> struct G { static constexpr int v = [](int x) { return x - 3; }(3); };\n";
    for (name, user) in [
        (
            "x06",
            "export template <class X> constexpr int vt = G<X>::v;\n\
             export inline int module_use() { return vt<int>; }\n",
        ),
        (
            "x07",
            "export template <class X> int f(int q = G<X>::v) { return q; }\n\
             export inline int module_use() { return f<int>(); }\n",
        ),
        (
            "x08",
            "export template <class X> struct H { static constexpr int w = G<X>::v; };\n\
             export inline int module_use() { return H<int>::w; }\n",
        ),
        (
            "x09",
            "export template <class X> constexpr int g() { return G<X>::v; }\n\
             export inline int module_use() { return g<int>(); }\n",
        ),
    ] {
        row(name, &format!("{g}{user}"), MAIN, Decision::D);
    }
}
