//! A class definition that a key read without naming the class is on a list
//! of the key, or of the declaration or body that read it (spec/ast.md
//! §18.14.11, WP-5834). Each program is compiled with and without `-DSPEC`,
//! which adds the explicit specialization `H<int>` and changes the answer.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

const BEFORE: &str = "struct B { };\n\
    template<class T> T &&dv() noexcept;\n\
    template<bool V> struct bc { static constexpr bool value = V; };\n\
    template<class T> concept Any = true;\n";

/// The dump of `file` and what the compiler says beside it.
fn run(dir: &Path, level: &str, extra: &[&str], file: &str) -> (String, String) {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fsyntax-only"])
        .args(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg(format!("-fclang-compat={level}"))
        .args(extra)
        .arg(file)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{file}, level {level}, {extra:?}:\n{stderr}");
    (String::from_utf8(out.stdout).unwrap(), stderr)
}

fn dump(dir: &Path, level: &str, extra: &[&str], source: &str) -> String {
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    run(dir, level, extra, "a.cpp").0
}

/// A program: `H` with one body and `H<int>` with another, then `more`.
fn program(primary: &str, special: &str, more: &str) -> String {
    format!(
        "{BEFORE}template<class T> struct H {primary};\n\
         #ifdef SPEC\ntemplate<> struct H<int> {special};\n#endif\n{more}"
    )
}

/// Whether the key whose text starts with `of` is certified, and the classes
/// on its list.
fn key<'a>(dump: &'a str, of: &str) -> (bool, Vec<&'a str>) {
    let start = format!("keys  key={of}@");
    let lines: Vec<&str> = dump.lines().filter(|l| l.starts_with(&start)).collect();
    let rows = lines.iter().find(|l| l.contains(" rows=")).unwrap_or_else(|| panic!("{dump}"));
    let reads = lines.iter().filter_map(|l| Some(l.split_once(" reads-class=")?.1));
    (rows.ends_with(" cert=1"), reads.collect())
}

/// Whether the entity named `of` has `class` on its list for `part`.
fn reads(dump: &str, of: &str, part: &str, class: &str) -> bool {
    let start = format!("reads-class  in={of}@");
    let end = format!(" part={part} class={class}");
    dump.lines().any(|l| l.starts_with(&start) && l.ends_with(&end))
}

/// The text of `H<int>` in a dump of [`program`].
fn changed(spec: bool) -> &'static str {
    if spec { "H<int>@7:19" } else { "H<int>@5:26" }
}

/// A certified base clause and a certified concept check list the class that
/// their expression completed.
#[test]
fn a_certified_key_lists_the_class_it_read() {
    let dir = scratch("class-reads-key");
    for (primary, special, clause) in [
        ("{ }", "{ int i; }", "__is_empty(H<T>)"),
        (": B { }", "{ }", "__is_base_of(B, H<T>)"),
        (": B { }", "{ }", "__is_convertible(H<T> *, B *)"),
        ("{ }", "{ ~H(); }", "__is_trivially_destructible(H<T>)"),
        ("{ }", "{ H(const H &) = delete; }", "__is_constructible(H<T>, const H<T> &)"),
        ("{ int m; }", "{ long m; }", "sizeof(dv<H<T>>().m) == sizeof(int)"),
        (
            "{ int m(int); char m(long); }",
            "{ int m(long); char m(int); }",
            "sizeof(dv<H<T>>().m(1)) == sizeof(int)",
        ),
    ] {
        for (of, asks) in [
            (
                "base-clause:S",
                format!("struct S : bc<{clause}> {{ }};\nstatic_assert(S<int>::value == W);"),
            ),
            ("sat:S", format!("concept S = Any<T> && {clause};\nstatic_assert(S<int> == W);")),
        ] {
            let source = program(primary, special, &format!("template<class T> {asks}\n"));
            for level in ["22", "19"] {
                for (spec, flags) in [(false, &["-DW=true"][..]), (true, &["-DW=false", "-DSPEC"])]
                {
                    let text = dump(&dir, level, flags, &source);
                    let (certified, classes) = key(&text, of);
                    assert!(certified, "level {level}, {flags:?}:\n{source}{text}");
                    assert!(classes.contains(&changed(spec)), "{level} {flags:?}\n{source}{text}");
                }
            }
        }
    }
}

/// What a function body read is on the function's list, not on that of the
/// key that calls it, and what a class is made of on the class's.
#[test]
fn a_body_and_a_declaration_have_lists_of_their_own() {
    let dir = scratch("class-reads-body");
    let dtor = "{ int *p; constexpr ~H() { *p = 2; } }";
    for (primary, special, more, of, part) in [
        ("{ }", "{ int i; }", "constexpr bool f() { return __is_empty(H<int>); }", "f", "body"),
        (
            "{ int *p; constexpr ~H() = default; }",
            dtor,
            "constexpr bool f() { int i = 1; { H<int> h{&i}; } return i == 1; }",
            "f",
            "body",
        ),
        (
            "{ static constexpr bool m() { return true; } }",
            "{ static constexpr bool m() { return false; } }",
            "struct D : H<int> { };\nconstexpr bool f() { return D::m(); }",
            "D",
            "declaration",
        ),
    ] {
        let source = program(
            primary,
            special,
            &format!(
                "{more}\ntemplate<class T> struct S : bc<(sizeof(T) > 0 && f())> {{ }};\n\
                 static_assert(S<int>::value == W);\n"
            ),
        );
        for level in ["22", "19"] {
            for (spec, flags) in [(false, &["-DW=true"][..]), (true, &["-DW=false", "-DSPEC"])] {
                let text = dump(&dir, level, flags, &source);
                let (certified, classes) = key(&text, "base-clause:S");
                assert!(certified, "level {level}, {flags:?}:\n{source}{text}");
                assert!(!classes.contains(&changed(spec)), "{level} {flags:?}\n{source}{text}");
                assert!(reads(&text, of, part, changed(spec)), "{level} {flags:?}\n{source}{text}");
                assert!(of == "f" || reads(&text, "f", "body", "D@9:8"), "{source}{text}");
            }
        }
    }
}

/// A class that no template has a say in is on no list, and the key keeps its
/// certificate.
#[test]
fn a_class_that_no_template_changes_is_not_listed() {
    let dir = scratch("class-reads-control");
    let source = format!(
        "{BEFORE}struct P {{ int i; }}; struct D : P {{ }};\n\
         template<class T> struct S : bc<__is_empty(T) || __is_base_of(P, T)> {{ }};\n\
         static_assert(S<D>::value);\n"
    );
    for level in ["22", "19"] {
        let text = dump(&dir, level, &[], &source);
        assert_eq!(key(&text, "base-clause:S"), (true, Vec::new()), "{text}");
    }
}

/// A key that reads a class whose declaration has a miss is not certified,
/// and says why. The initializer of `den` has no key (WP-6393), so what it
/// read of `gcd` is on no list.
#[test]
fn a_class_with_a_miss_charges_its_readers() {
    const SOURCE: &str = "template<long A, long B> struct gcd { static constexpr long value = 1; };\n\
        #ifdef SPEC\n\
        template<> struct gcd<1, 10> { static constexpr long value = 5; };\n\
        #endif\n\
        template<long N, long D> struct ratio {\n\
        static constexpr long den = D / gcd<N, D>::value; typedef ratio<N, den> type; };\n\
        template<class R, class P> struct dur { using period = typename P::type; };\n\
        template<class C, class U = typename C::duration> struct S { U u; };\n\
        struct sys { using duration = dur<long, ratio<1, 10>>;\n\
        using period = duration::period; };\n\
        struct gps { using duration = dur<long, sys::period>; using tp = S<gps>; };\n";
    let dir = scratch("class-reads-miss");
    for level in ["22", "19"] {
        for flags in [&[][..], &["-DSPEC"]] {
            let text = dump(&dir, level, flags, SOURCE);
            let (certified, classes) = key(&text, "default:S");
            assert!(!certified && classes == ["gps@11:8"], "level {level}, {flags:?}\n{text}");
            assert!(text.contains(" reason=miss-in-class"), "{text}");
        }
    }
}

/// A constant evaluation that adds to the evaluator's tables does it for all
/// classes the unit has by then. Which classes these are depends on the code
/// before, so they are on no list: an earlier evaluation in the file changes
/// nothing in the dump.
#[test]
fn an_earlier_evaluation_changes_no_list() {
    let dir = scratch("class-reads-order");
    let pair = "template<class T> struct Pair : B, H<T> { constexpr Pair() { } };\n\
        template<class T> union UT { char c; Pair<T> p; constexpr UT() : p() { } };\n\
        constexpr Pair<int> *pp = nullptr; constexpr UT<int> *pu = nullptr;\n\
        Pair<int> pc; UT<int> uc;\n";
    for (primary, special) in
        [("{ int v = 8; constexpr H() { } }", "{ int v = 9; int e[4] = {}; constexpr H() { } }")]
    {
        for clause in [
            "sizeof(T) * 2 == 8",
            "[] { Pair<T> a[2]; return a[1].v; }() == 8",
            "static_cast<const H<T> &>(Pair<T>()).v == 8",
            "[] { UT<T> u; return u.p.v; }() == 8",
        ] {
            let source = |line: &str| {
                program(
                    primary,
                    special,
                    &format!(
                        "{pair}{line}\ntemplate<class T> struct S : bc<({clause})> {{ }};\n\
                         S<int> x;\n"
                    ),
                )
            };
            for level in ["22", "19"] {
                for flags in [&[][..], &["-DSPEC"]] {
                    let alone = dump(&dir, level, flags, &source(""));
                    let after = dump(&dir, level, flags, &source("static_assert(1 + 1 == 2);"));
                    assert_eq!(alone, after, "level {level}, {flags:?}: {clause}");
                    if clause.starts_with("sizeof(T)") {
                        assert_eq!(key(&alone, "base-clause:S").1, [""; 0], "{alone}");
                    }
                }
            }
        }
    }
}

/// The lists come back from a PCH and from a module interface, replayed or as
/// an image.
#[test]
fn the_lists_are_carried_by_a_pch_and_a_module() {
    const TYPES: &str = "export template<bool V> struct bc { };\n\
        export template<class T> struct H { };\n\
        export struct D : H<int> { };\n\
        export constexpr bool f() { return __is_empty(H<int>); }\n\
        export template<class T> struct S : bc<__is_empty(H<T>)> { };\n\
        export template<class T> struct R : bc<(__is_empty(T) && f())> { };\n\
        export S<int> s;\n";
    const USE: &str = "S<long> a; R<D> b;\n";
    let dir = scratch("class-reads-carried");
    std::fs::write(dir.join("h.h"), TYPES.replace("export ", "")).unwrap();
    std::fs::write(dir.join("use.cpp"), USE).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\n{TYPES}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{USE}")).unwrap();
    let build = |args: &[&str]| {
        let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .current_dir(&dir)
            .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fclang-compat=22"])
            .arg("-fkiln-written-ref-keys")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}\n{}", String::from_utf8_lossy(&out.stderr));
    };
    // The names of the classes, without the places, which differ by a line.
    let check = |text: &str| {
        let names = |of: &str| -> (bool, Vec<String>) {
            let start = format!("keys  key={of}@");
            let lines: Vec<&str> = text.lines().filter(|l| l.starts_with(&start)).collect();
            let certified = lines.iter().any(|l| l.ends_with(" cert=1"));
            let class = |l: &&str| {
                Some(l.split_once(" reads-class=")?.1.split('@').next().unwrap().to_owned())
            };
            (certified, lines.iter().filter_map(class).collect())
        };
        assert_eq!(
            names("base-clause:S"),
            (true, vec!["H<int>".to_owned(), "H<long>".to_owned()]),
            "{text}"
        );
        assert_eq!(names("base-clause:R"), (true, vec!["D".to_owned()]), "{text}");
        for (of, part) in [("f", "body"), ("D", "declaration")] {
            let start = format!("reads-class  in={of}@");
            let class = format!(" part={part} class=H<int>@");
            let listed = text.lines().any(|l| l.starts_with(&start) && l.contains(&class));
            assert!(listed, "{of}:\n{text}");
        }
    };
    build(&["-x", "c++-header", "h.h", "-o", "on.pch"]);
    let (pch, notes) =
        run(&dir, "22", &["-v", "-fkiln-pch-snapshot=load", "-include-pch", "on.pch"], "use.cpp");
    assert!(notes.contains("'on.pch': snapshot matches; restoring it"), "{notes}");
    check(&pch);
    build(&["--precompile", "m.cppm", "-o", "m.pcm"]);
    build(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
    check(&run(&dir, "22", &["-fmodule-file=m=m.pcm"], "import.cpp").0);
    let image = ["-fmodule-file=m=image.pcm", "-fkiln-bmi-image"];
    check(&run(&dir, "22", &image, "import.cpp").0);
}
