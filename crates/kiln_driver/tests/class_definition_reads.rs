//! A class definition that a key read without naming the class is on a list
//! of the key, or of the declaration or body that read it (spec/ast.md
//! §18.14.11, WP-5834). Each program is compiled with and without `-DSPEC`,
//! which adds the explicit specialization `H<int>` and changes the answer.
#![forbid(unsafe_code)]

mod record;
mod scratch;

use std::path::Path;
use std::process::Command;

use record::Record;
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

/// `H<int>` as a dump of [`program`] names it.
fn changed(spec: bool) -> &'static str {
    if spec { "H<int>@7:19 from=explicit" } else { "H<int>@5:26 from=primary" }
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

/// A class written outside templates that has no definition where a check asks
/// for it counts, defined later or not: nothing in the key leads to the place
/// where a program defines it. A specialization is on the list instead.
#[test]
fn a_class_read_without_a_definition_counts() {
    let dir = scratch("class-reads-undefined");
    let body = "{ int m; int f(); void operator=(int); int operator+(int); int operator*(); }";
    let forms = [
        "requires(T &t) { t.m; }",
        "requires(T &&t) { t.f(); }",
        "requires(const T &t) { t.m; }",
        "requires(T &t) { { t.f() }; }",
        "requires(T &t) { t = 1; }",
        "requires(T &t) { t + 1; }",
        "requires(T &t) { *t; }",
        "requires(T &t) { sizeof(t); }",
        "requires(T &t) { requires sizeof(t) == 4; }",
        "Any<T> && requires(T &t) { t.m; }",
    ];
    // The declaration, the definition, the name, and whether a template
    // defines the class.
    let classes = [
        ("struct F;", "struct F", "F", false),
        (
            "template<class T> struct G; template<> struct G<int>;",
            "template<> struct G<int>",
            "G<int>",
            false,
        ),
        ("template<class T> struct G;", "template<class T> struct G", "G<int>", true),
    ];
    for form in forms {
        for (declared, defined, name, by_template) in classes {
            let source = format!(
                "{declared}\n#ifdef EARLY\n{defined} {body};\n#endif\n\
                 template<class T> concept Any = true;\n\
                 template<class T> concept K = {form};\nstatic_assert(K<{name}> == HOLDS);\n\
                 #ifdef LATE\n{defined} {body};\n#endif\n"
            );
            for level in ["22", "19"] {
                for flags in [&["-DHOLDS=false"][..], &["-DHOLDS=false", "-DLATE"]] {
                    let text = dump(&dir, level, flags, &source);
                    let (certified, classes) = key(&text, "sat:K");
                    let at = format!("`{form}` of {name}, level {level}, {flags:?}\n{text}");
                    assert!(!certified || by_template, "{at}");
                    let listed = classes.iter().any(|c| c.starts_with(&format!("{name}@")));
                    assert!(!certified || listed, "{at}");
                }
                dump(&dir, level, &["-DHOLDS=true", "-DEARLY"], &source);
            }
        }
    }
}

/// A member that a class written outside templates only declares can be
/// defined through a name that a template chooses, and where the choice is
/// another class nothing leads there: a check that asks for the member counts
/// (WP-5143). It is certified, and leads to the choice, where the class has the
/// definition.
#[test]
fn a_member_that_is_only_declared_counts() {
    let dir = scratch("class-reads-open-member");
    let members = [
        ("static const int s;", "constexpr int GMO::s = 1;", "T::s"),
        ("static constexpr int f();", "constexpr int GMO::f() { return 1; }", "T::f()"),
        ("struct N;", "struct GMO::N { };", "sizeof(typename T::N)"),
        (
            "template<class X> static constexpr int g(X);",
            "template<class X> constexpr int GMO::g(X) { return 1; }",
            "T::g(0)",
        ),
        ("static auto a();", "auto GMO::a() { return 1; }", "sizeof(T::a())"),
        ("static int x[];", "int GMO::x[2];", "sizeof(T::x)"),
        (
            "template<class X> static constexpr int g(X) { return 2; }",
            "template<> constexpr int GMO::g<int>(int) { return 1; }",
            "1 / (T::g(0) == 1)",
        ),
        (
            "struct M { template<class X> static constexpr int g(X) { return 2; } }; static constexpr M m() { return {}; }",
            "template<> constexpr int GMO::M::g<int>(int) { return 1; }",
            "1 / (T::m().g(0) == 1)",
        ),
    ];
    for (member, definition, read) in members {
        let source = format!(
            "struct A {{ {member} }};\nstruct B {{ {member} }};\n\
             template<class T> struct Pick {{ using type = A; }};\n\
             #ifdef FLIP\ntemplate<> struct Pick<int> {{ using type = B; }};\n#endif\n\
             using GMO = Pick<int>::type;\n{definition}\n\
             template<class T, T V> struct IC {{ }};\n\
             template<class T> concept K = requires {{ typename IC<int, int({read})>; }};\n\
             static_assert(K<A> == HOLDS);\n"
        );
        for level in ["22", "19"] {
            for (flags, holds) in
                [(["-DHOLDS=true", "-UFLIP"], true), (["-DHOLDS=false", "-DFLIP"], false)]
            {
                let text = dump(&dir, level, &flags, &source);
                let at = format!("{member} at level {level}, {flags:?}\n{text}");
                assert!(holds || !key(&text, "sat:K").0, "{at}");
            }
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

/// Whether what the key `sat:K` leads to names the class `X<int *>`.
fn names_x(text: &str) -> bool {
    Record::new(text).reached(|k| k.starts_with("sat:K@")).iter().any(|r| r.contains("X<int *>@"))
}

/// A class that the signature of a function template completes is one that
/// the constraint which calls it leads to: on the key's own list when the
/// check formed the signature, and through the specialization that a row
/// names when an earlier use did.
#[test]
fn a_signature_that_completes_a_class_leads_to_it() {
    let dir = scratch("class-reads-signature");
    // The templates that a check calls, the call for `T *p` that has the size
    // 1 when `X<T *>` is complete, and whether a class is read at all.
    let completes = "++*(X<T *> **)0";
    let forms = [
        (format!("template<class T> auto mk(T *) -> decltype({completes}, char());"), "mk(p)"),
        (format!("template<class T> char mk(T *, decltype({completes}, 0) = 0);"), "mk(p)"),
        (format!("template<class T, class = decltype({completes})> char mk(T *);"), "mk(p)"),
        (format!("template<class T, decltype({completes}, 0) = 0> char mk(T *);"), "mk(p)"),
        (format!("template<class T, class = decltype({completes})> char mk(int);"), "mk<T>(0)"),
        (
            format!(
                "struct Z {{ template<class T, class = decltype({completes})> Z(T *); }}; char mk(Z);"
            ),
            "mk(p)",
        ),
        (
            format!(
                "struct E {{ template<class T, class = decltype({completes})> static char f(T *); \
                 static char (&f(...))[2]; }};"
            ),
            "E::f(p)",
        ),
        ("template<class T> auto mk(T *) -> decltype((X<T *> **)0, char());".to_owned(), "mk(p)"),
    ];
    for (form, (declaration, call)) in forms.iter().enumerate() {
        let reads = form != 7;
        for early in [false, true] {
            let other = if call.contains("<T>") {
                "template<class T> char (&mk(...))[2];"
            } else {
                "char (&mk(...))[2];"
            };
            let types = |export: &str| {
                let before = call.replace("<T>", "<int>").replace("(p)", "((int *)0)");
                format!(
                    "{export}template<class T> struct X;\n\
                     #ifndef FLIP\n{export}template<class T> struct X<T *> {{ int x; }};\n\
                     #else\n{export}template<class T> struct X<T *>;\n#endif\n\
                     {export}template<class T> struct nm {{ }};\n\
                     {export}{declaration} {export}{other}\n{}\
                     {export}template<class T> concept K = requires(T *p) {{ typename nm<T>;\n\
                     sizeof(char[sizeof({call}) == 1 ? 1 : -1]); }};\n\
                     {export}template<bool> struct user {{ }};\n\
                     {export}extern user<K<int>> held;\n",
                    if early {
                        format!("{export}extern char pre[sizeof({before})];\n")
                    } else {
                        String::new()
                    },
                )
            };
            std::fs::write(dir.join("m.cppm"), format!("export module m;\n{}", types("export ")))
                .unwrap();
            std::fs::write(dir.join("h.h"), types("")).unwrap();
            let asks = "static_assert(K<int> == W);\n";
            std::fs::write(dir.join("use.cpp"), asks).unwrap();
            std::fs::write(dir.join("import.cpp"), format!("import m;\n{asks}")).unwrap();
            for level in ["22", "19"] {
                for flags in [["-DW=true", "-UFLIP"], ["-DW=false", "-DFLIP"]] {
                    let flags = if reads { flags } else { ["-DW=true", flags[1]] };
                    let build = |args: &[&str]| {
                        let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
                        let out = Command::new(kiln)
                            .current_dir(&dir)
                            .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20"])
                            .arg(format!("-fclang-compat={level}"))
                            .arg("-fkiln-written-ref-keys")
                            .args(flags)
                            .args(args)
                            .output()
                            .unwrap();
                        let stderr = String::from_utf8_lossy(&out.stderr);
                        assert!(out.status.success(), "{args:?}\n{stderr}");
                    };
                    let check = |how: &str, extra: &[&str], file: &str| {
                        let extra: Vec<&str> = extra.iter().chain(&flags).copied().collect();
                        let (text, _) = run(&dir, level, &extra, file);
                        let at = format!("{how}, level {level}, {flags:?}, early: {early}");
                        assert_eq!(names_x(&text), reads, "{at}\n{declaration}\n{text}");
                        // The check that fails counts the operand it left out.
                        let holds = !reads || flags[0] == "-DW=true";
                        assert_eq!(key(&text, "sat:K").0, holds, "{at}\n{declaration}\n{text}");
                    };
                    check("text", &["-include", "h.h"], "use.cpp");
                    build(&["-x", "c++-header", "h.h", "-o", "on.pch"]);
                    check("PCH", &["-include-pch", "on.pch"], "use.cpp");
                    build(&["--precompile", "m.cppm", "-o", "m.pcm"]);
                    check("module", &["-fmodule-file=m=m.pcm"], "import.cpp");
                    build(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
                    let image = ["-fmodule-file=m=image.pcm", "-fkiln-bmi-image"];
                    check("image", &image, "import.cpp");
                }
            }
        }
    }
}

/// A check that names nothing has no key, so it has nowhere to keep the class
/// it reads: it counts, and the partial specialization that it constrains is
/// not certified.
#[test]
fn a_clause_that_names_nothing_counts_the_class_it_reads() {
    let dir = scratch("class-reads-clause");
    for (clause, special) in [
        ("requires(T &t) { t.~T(); }", "{ ~H() = delete; }"),
        ("requires(T t[2]) { 1; }", "{ virtual void f() = 0; }"),
    ] {
        for argument in ["H<int>", "D"] {
            let more = format!(
                "struct D : H<int> {{ }};\n\
                 template<class T> struct R {{ static constexpr bool value = false; }};\n\
                 template<class T> requires {clause}\n\
                 struct R<T> {{ static constexpr bool value = true; }};\n\
                 static_assert(R<{argument}>::value == W);\n"
            );
            let source = program("{ }", special, &more);
            for level in ["22", "19"] {
                for flags in [&["-DW=true"][..], &["-DW=false", "-DSPEC"]] {
                    let text = dump(&dir, level, flags, &source);
                    assert!(!key(&text, "partial:R").0, "level {level}, {flags:?}\n{source}{text}");
                }
            }
        }
    }
}

/// `__is_base_of` asks for the derived class and what it is derived from: an
/// edit of a class in between is on the list. The other class is only named,
/// also when the derived one is not defined before the question.
#[test]
fn a_base_test_reads_the_derived_class_only() {
    let more = "struct Late;\n\
        template<class T> struct M : H<T> { };\n\
        template<class T, class U> inline constexpr bool is_base = __is_base_of(T, U);\n\
        constexpr bool a = is_base<B, M<int>>, b = is_base<Late, M<int>>;\n\
        constexpr bool c = is_base<Late, M<long>>;\n";
    let source = program(": B { }", "{ }", more);
    let dir = scratch("class-reads-base-of");
    for level in ["22", "19"] {
        for (spec, flags) in [(false, &[][..]), (true, &["-DSPEC"])] {
            let text = dump(&dir, level, flags, &source);
            let list = |arguments: &str| {
                let start = format!("keys  key=var-init:is_base@11:50<{arguments}> ");
                let lines = text.lines().filter_map(|l| l.strip_prefix(&start));
                assert!(lines.clone().any(|l| l.ends_with(" cert=1")), "level {level}\n{text}");
                lines.filter_map(|l| l.strip_prefix("reads-class=")).collect::<Vec<_>>()
            };
            let h = changed(spec);
            for arguments in ["B, M<int>", "Late, M<int>"] {
                assert_eq!(
                    list(arguments),
                    [h, "M<int>@10:26 from=primary"],
                    "level {level}, {flags:?}\n{text}"
                );
            }
            let other = list("Late, M<long>");
            assert_eq!(
                other,
                ["H<long>@5:26 from=primary", "M<long>@10:26 from=primary"],
                "level {level}\n{text}"
            );
        }
    }
}

/// The checks of a function that is defined on demand, and of a call's
/// argument between the steps of a deduction that then fails, belong to no
/// record that is open around them (spec/ast.md §18.14.11). The build's own
/// audit of definition lookups agrees: it reports nothing for the programs at
/// the end.
#[test]
fn a_definition_on_demand_is_no_read_of_the_record_around_it() {
    let dir = scratch("class-reads-demand");
    // An argument is converted to a parameter type between two steps: the key
    // of the deduction names no argument and lists none, the caller does.
    let call = "template<class T> struct id { using type = T; };\n\
        template<class T> constexpr char f(typename id<T>::type, T *) { return 1; }\n\
        template<class T> constexpr long f(...) { return 1; }\n\
        template<class T> using A = id<decltype(f<T>(dv<H<T>>(), (T *)0))>;\n\
        int v = sizeof(A<int>::type);\n";
    let at_scope = call.replace("template<class T> using A = id<decltype(", "int w = sizeof(");
    let at_scope =
        at_scope.replace("f<T>(dv<H<T>>(), (T *)0))>;", "f<int>(dv<H<int>>(), (int *)0));");
    let at_scope = at_scope.replace("int v = sizeof(A<int>::type);\n", "");
    let special = "{ constexpr operator int() const { return 1; } }";
    let (call, at_scope) = (program("{ }", special, call), program("{ }", special, &at_scope));
    // A parameter by value is checked before the body of `size<int>` opens;
    // the caller and the body each list the class for themselves.
    let value = "template<class T> constexpr int size(H<T> s) { return sizeof(s); }\n\
        template<class T> constexpr int get() { return size(H<T>()); }\n\
        int n = get<int>();\n";
    let value = program("{ char c; }", "{ char c[2]; }", value);
    // The value of `e<int>` counts nothing, and the definition of its class
    // decides that. The declaration around the body is asked for it.
    let object = "template<class T> inline constexpr H<T> e{};\n\
        struct Op { template<class... T> constexpr auto operator()(T...) const {\n\
        if constexpr (sizeof...(T) == 0) return e<int>; else return 1; } };\n";
    let object = program("{ }", "{ }", object);
    for level in ["22", "19"] {
        for (spec, flags) in [(false, &[][..]), (true, &["-DSPEC"])] {
            let h = changed(spec);
            let text = dump(&dir, level, flags, &call);
            let (certified, list) = key(&text, "alias:A");
            assert!(certified && list.contains(&h), "level {level}, {flags:?}\n{text}");
            let conversion =
                |l: &&str| l.starts_with("keys  key=deduce:f(") && l.contains("H<int>");
            assert_eq!(text.lines().find(conversion), None, "level {level}\n{text}");
            // At namespace scope the row of the call names the class.
            let text = dump(&dir, level, flags, &at_scope);
            let row = text.lines().find(|l| l.contains("  expr  'f' -> f<int>@"));
            let (_, at) = h.split_once(' ').unwrap().0.split_once('@').unwrap();
            let class = format!(" adl-cls=H@{at} ");
            assert!(row.is_some_and(|l| l.contains(&class)), "level {level}, {flags:?}\n{text}");
            let text = dump(&dir, level, flags, &value);
            for of in ["get<int>", "size<int>"] {
                assert!(reads(&text, of, "body", h), "{of}, level {level}, {flags:?}\n{text}");
            }
            let text = dump(&dir, level, flags, &object);
            assert!(reads(&text, "Op", "declaration", h), "level {level}, {flags:?}\n{text}");
        }
        for source in [
            // A constructor that is first needed in the body of `f`.
            "namespace std { template<class T> constexpr T *addressof(T &r) noexcept {\n\
                 return __builtin_addressof(r); } }\n\
             template<class C> struct Sink { C c; };\n\
             template<class C> struct It { Sink<C> *p;\n\
                 constexpr explicit It(Sink<C> &s) : p(std::addressof(s)) { } };\n\
             void f(Sink<char> &s) { It<char> i(s); }\n",
            // A call with a class that a generic lambda's operator takes.
            "template<class T> struct rr { using type = T; };\n\
             template<class T> struct rr<T &> { using type = T; };\n\
             template<class T> constexpr T &&fwd(typename rr<T>::type &t) noexcept {\n\
                 return static_cast<T &&>(t); }\n\
             template<class T> constexpr T &&fwd(typename rr<T>::type &&t) noexcept {\n\
                 return static_cast<T &&>(t); }\n\
             struct V { template<class T> int operator()(T &) const; };\n\
             template<class T> struct A { template<class F> int visit(F &&f) { return f(*this); } };\n\
             template<class F, class T> int call(F &&f, A<T> a) { return a.visit(fwd<F>(f)); }\n\
             template<class T> int g(A<T> &a) { return call(V(), a); }\n\
             int h(A<int> a) { return g(a); }\n",
            // The exception specification of `sw<H>`, first needed in the
            // body of `f`. Whatever reads it counts it.
            "template<bool B> struct ic { static constexpr bool value = B; };\n\
             template<class T> struct nmc : ic<__is_nothrow_constructible(T, T &&)> { };\n\
             template<class T> constexpr int sw(T &) noexcept(nmc<T>::value) { return 1; }\n\
             struct H { int i; };\n\
             constexpr int f(H a) { return sw(a); }\n",
        ] {
            dump(&dir, level, &[], source);
        }
    }
}

/// What a function that is defined on demand reads is on its own lists, not
/// on that of the body that needed it first. If nothing holds it, a key that
/// asks for it is not certified.
#[test]
fn a_caller_does_not_list_what_a_definition_on_demand_reads() {
    let dir = scratch("class-reads-demand-holder");
    // The parameter of `addressof` is a reference to `Sink<char>`: no answer
    // depends on the class, so nothing lists it. By value, the body does.
    let parameter = "namespace std { template<class T> constexpr T *addressof(T &r) noexcept {\n\
            return __builtin_addressof(r); } }\n\
        template<class C> struct Sink { C c; };\n\
        template<class C> struct It { Sink<C> *p;\n\
            constexpr explicit It(Sink<C> &s) : p(std::addressof(s)) { } };\n\
        void f(Sink<char> &s) { It<char> i(s); }\n\
        template<class T> constexpr int size(Sink<T> s) { return sizeof(s); }\n\
        template<class T> constexpr int by_value() { return size(Sink<T>()); }\n\
        int n = by_value<char>();\n";
    let exception = "template<bool B> struct ic { static constexpr bool value = B; };\n\
        template<class T> T &&dv() noexcept;\n\
        template<class T> struct nmc : ic<__is_nothrow_constructible(T, T &&)> { };\n\
        template<class T> constexpr int sw(T &) noexcept(nmc<T>::value) { return 1; }\n\
        struct K { int i; };\n\
        constexpr int f(K a) { return sw(a); }\n\
        template<class T> struct S : ic<noexcept(sw(dv<T &>()))> { };\n\
        template<class T> concept C = noexcept(sw(dv<T &>()));\n\
        static_assert(S<K>::value && C<K>);\n";
    let has = |text: &str, of: &str, class: &str| {
        let (start, class) = (format!("reads-class  in={of}@"), format!(" class={class}@"));
        text.lines().any(|l| l.starts_with(&start) && l.contains(&class))
    };
    for level in ["22", "19"] {
        let text = dump(&dir, level, &[], parameter);
        assert!(!has(&text, "f", "Sink<char>"), "level {level}\n{text}");
        for of in ["by_value<char>", "size<char>"] {
            assert!(has(&text, of, "Sink<char>"), "{of}, level {level}\n{text}");
        }
        let text = dump(&dir, level, &[], exception);
        assert!(!has(&text, "f", "nmc<K>"), "level {level}\n{text}");
        for of in ["base-clause:S", "sat:C"] {
            assert!(!key(&text, of).0, "{of}, level {level}\n{text}");
        }
    }
}

/// The base clause of a member class has its own key as that of a class
/// template does, and the key lists what the clause reads.
#[test]
fn the_base_clause_of_a_member_class_lists_what_it_reads() {
    let dir = scratch("class-reads-member-base");
    let more = "template<class T> struct V { struct I : bc<__is_empty(H<T>)> { }; I i; };\n\
        template<class T> struct S : bc<__is_empty(H<T>)> { };\n\
        static_assert(V<int>().i.value == W && S<int>::value == W);\n";
    let source = program("{ }", "{ int i; }", more);
    // `noexcept` reads the specification of a constructor, which counts.
    let counted = "template<class T> struct N { N() noexcept(sizeof(T) == 4); };\n\
        template<class T> struct V { struct I : bc<noexcept(N<T>())> { }; I i; };\n\
        template<class T> struct S : bc<noexcept(N<T>())> { };\n\
        static_assert(V<int>().i.value && S<int>::value);\n";
    let counted = format!("{BEFORE}{counted}");
    for level in ["22", "19"] {
        for (spec, flags) in [(false, &["-DW=true"][..]), (true, &["-DW=false", "-DSPEC"])] {
            let text = dump(&dir, level, flags, &source);
            for of in ["base-clause:V::I", "base-clause:S"] {
                let (certified, classes) = key(&text, of);
                assert!(certified, "{of}, level {level}, {flags:?}\n{text}");
                assert!(classes.contains(&changed(spec)), "{of}, {level} {flags:?}\n{text}");
            }
        }
        let text = dump(&dir, level, &[], &counted);
        for of in ["base-clause:V::I", "base-clause:S"] {
            assert!(!key(&text, of).0, "{of}, level {level}\n{text}");
        }
    }
}

/// An alias whose question completes a class has no row that names the class
/// or its base: the lines of its list name them.
#[test]
fn an_alias_lists_the_classes_it_asks_about() {
    let dir = scratch("class-reads-alias");
    let e = "template<class T> struct E : H<T> { };\n";
    for (clause, more, before, after) in [
        ("__is_empty(H<T>)", "", 1, 2),
        ("__is_constructible(H<T>, int)", "", 2, 1),
        ("__is_empty(E<T>)", e, 1, 2),
    ] {
        let source = format!(
            "{more}template<class T> using A = int[{clause} ? 1 : 2];\n\
             static_assert(sizeof(A<int>) == N * sizeof(int));\n"
        );
        let source = program("{ }", "{ int i; }", &source);
        for level in ["22", "19"] {
            for (spec, size, flags) in [(false, before, &[][..]), (true, after, &["-DSPEC"])] {
                let size = format!("-DN={size}");
                let flags: Vec<&str> = flags.iter().copied().chain([size.as_str()]).collect();
                let text = dump(&dir, level, &flags, &source);
                let (certified, classes) = key(&text, "alias:A");
                assert!(certified, "level {level}, {flags:?}\n{source}{text}");
                let derived = (!more.is_empty()).then_some("E<int>@9:26 from=primary");
                let want: Vec<&str> = derived.into_iter().chain([changed(spec)]).collect();
                assert_eq!(classes, want, "level {level}, {flags:?}\n{source}{text}");
            }
        }
    }
}

/// A base clause whose template-argument is a default one has no key. The
/// class is on the list of the derived one, and the key of the default
/// argument, which is found by the name of the class, lists what it read.
#[test]
fn a_default_argument_in_a_base_clause_leads_to_what_it_read() {
    let dir = scratch("class-reads-default");
    let more = "template<class U, class V = bc<__is_empty(H<U>)>> struct Df { using type = V; };\n\
        template<class U> struct G : Df<U> { };\n\
        template<class T> using A = bc<G<T>::type::value>;\n\
        static_assert(A<int>::value == W);\n";
    let source = program("{ }", "{ int i; }", more);
    for level in ["22", "19"] {
        for (spec, flags) in [(false, &["-DW=true"][..]), (true, &["-DW=false", "-DSPEC"])] {
            let text = dump(&dir, level, flags, &source);
            let (certified, classes) = key(&text, "alias:A");
            assert!(certified, "level {level}, {flags:?}\n{text}");
            assert!(
                classes.contains(&"G<int>@10:26 from=primary"),
                "level {level}, {flags:?}\n{text}"
            );
            let base = "Df<int>@9:58 from=primary";
            assert!(reads(&text, "G<int>", "declaration", base), "{level} {flags:?}\n{text}");
            let start = "keys  key=default:Df@9:58<int>#1 ";
            let lines = text.lines().filter_map(|l| l.strip_prefix(start));
            assert!(lines.clone().any(|l| l.ends_with(" cert=1")), "level {level}\n{text}");
            let list = format!("reads-class={}", changed(spec));
            assert!(lines.clone().any(|l| l == list), "level {level}, {flags:?}\n{text}");
        }
    }
}

/// The line of a class says which definition it has: that of the primary
/// template, of a partial specialization with its arguments, or its own, and
/// for a member class that of the class around it. Each program is compiled
/// before and after an edit of which only this word (and the position of the
/// definition) tells: the names of the classes are the same.
#[test]
fn a_class_on_a_list_says_which_definition_it_has() {
    let dir = scratch("class-reads-from");
    let primary = "template<class T, class U = void> struct Q { struct I { }; };\n";
    let partial = "template<class T> struct Q<T *, void> { int i; struct I { int i; }; };\n";
    let explicit = "template<> struct Q<int *> { int i; struct I { int i; }; };\n";
    let member = "template<> struct Q<int *>::I { int i; };\n";
    let empty = "template<class T> using A = bc<__is_empty(Q<T>)>;\nA<int *> *a;\n";
    let inner = "template<class T> using A = bc<__is_empty(typename Q<T>::I)>;\nA<int *> *a;\n";
    // An undefined class is asked for by a concept, which it does not satisfy.
    let late = "template<class T, class U = void> struct Q;\n";
    let defined = "template<class T, class U> struct Q { };\n";
    let asks = "template<class T> concept A = requires { sizeof(Q<T>); };\nbool a = A<int *>;\n";
    for (template, edit, use_, class, before, after) in [
        (primary, explicit, empty, "Q<int *>", "primary", "explicit"),
        (primary, partial, empty, "Q<int *>", "primary", "partial:<T *, void>"),
        (primary, explicit, inner, "Q<int *>::I", "primary", "explicit"),
        (primary, partial, inner, "Q<int *>::I", "primary", "partial:<T *, void>"),
        (primary, member, inner, "Q<int *>::I", "primary", "explicit"),
        (late, defined, asks, "Q<int *>", "undefined", "primary"),
    ] {
        let source = format!("{BEFORE}{template}#ifdef SPEC\n{edit}#endif\n{use_}");
        for level in ["22", "19"] {
            let list = |flags: &[&str]| -> Vec<String> {
                let text = dump(&dir, level, flags, &source);
                let key = key(&text, if use_ == asks { "sat:A" } else { "alias:A" });
                let without_place = |read: &&str| {
                    let (class, rest) = read.split_once('@').unwrap();
                    format!("{class} {}", rest.split_once(' ').map_or("", |(_, from)| from))
                };
                let of_q = key.1.iter().map(without_place).filter(|r| r.starts_with("Q<"));
                of_q.collect()
            };
            assert!(
                list(&[]).contains(&format!("{class} from={before}")),
                "{:?}\n{source}",
                list(&[])
            );
            let edited = list(&["-DSPEC"]);
            assert!(edited.contains(&format!("{class} from={after}")), "{edited:?}\n{source}");
        }
    }
    // A class that is no specialization has no such word.
    let source = format!(
        "{BEFORE}struct M {{ struct I {{ }}; }};\n{}",
        inner.replace("Q<T>::", "T::").replace("int *", "M")
    );
    let text = dump(&dir, "22", &[], &source);
    let (_, classes) = key(&text, "alias:A");
    assert!(classes.iter().all(|c| !c.contains(" from=")), "{text}");
}

/// Two partial specializations with the same arguments that only a constraint
/// tells apart have different words: the field `constraint=`. The texts are
/// those of the syntax tree, on one line.
#[test]
fn a_partial_specialization_on_a_list_says_its_constraints() {
    let dir = scratch("class-reads-constraint");
    // The class before and after, the two heads, and the texts of these.
    for (class, edited, heads, texts) in [
        (
            "int i;",
            "int i, j;",
            ["class T> requires (sizeof(T) == 4)", "class T> requires (sizeof(T) == 8)"],
            ["(sizeof(T) == 4)", "(sizeof(T) == 8)"],
        ),
        (
            "",
            "int i;",
            ["class T> requires (__is_empty(T))", "class T> requires (!__is_empty(T))"],
            ["(__is_empty(T))", "(!__is_empty(T))"],
        ),
        ("using c = int;", "using d = int;", ["C T>", "D T>"], ["C<T>", "D<T>"]),
        (
            "using c = int;",
            "using d = int;",
            ["C T> requires C<T> || D<T>", "class T> requires\n  D<T> // that\n &&   ONE"],
            ["C<T> && (C<T> || D<T>)", "D<T> && (sizeof(T) == 1)"],
        ),
    ] {
        let source = format!(
            "{BEFORE}#ifdef SPEC\nstruct P {{ {edited} }};\n#else\nstruct P {{ {class} }};\n#endif\n\
             #define ONE (sizeof(T) == 1)\n\
             template<class T> concept C = requires {{ typename T::c; }};\n\
             template<class T> concept D = requires {{ typename T::d; }};\n\
             template<class T> struct Q;\n\
             template<{}\nstruct Q<T> {{ }};\ntemplate<{}\nstruct Q<T> {{ int i; }};\n\
             template<class T> using A = bc<__is_empty(Q<T>)>;\nA<P> *a;\n",
            heads[0], heads[1]
        );
        for level in ["22", "19"] {
            for (flags, text) in [(&[][..], texts[0]), (&["-DSPEC"][..], texts[1])] {
                let dump = dump(&dir, level, flags, &source);
                let (_, classes) = key(&dump, "alias:A");
                let of_q = classes.iter().find(|c| c.starts_with("Q<P>@")).unwrap();
                let word = of_q.split_once(' ').unwrap().1;
                assert_eq!(
                    word,
                    format!("from=partial:<T> constraint={text}"),
                    "{level}\n{source}"
                );
            }
        }
    }
}

/// A requirement that makes an object of a specialization, or names a member of
/// it, lists the class. Nothing else in the key says that the program gave the
/// class a definition of its own.
#[test]
fn a_requirement_over_a_class_lists_it() {
    let dir = scratch("class-reads-requirement");
    let source = "struct S { };\n\
        template<class T> struct I { int a; };\n\
        #ifdef SPEC\n\
        template<> struct I<S> { I() = delete; I(int); };\n\
        #endif\n\
        template<class T> concept C0 = requires { I<T>{}; };\n\
        template<class T> concept C1 = requires { I<T>(); };\n\
        template<class T> concept C2 = requires { new I<T>; };\n\
        template<class T> concept C3 = requires(I<T> &i) { i.a; };\n\
        static_assert(C0<S> == W && C1<S> == W && C2<S> == W && C3<S> == W);\n";
    for level in ["22", "19"] {
        for (flags, class) in [
            (&["-DW=true"][..], "I<S>@2:26 from=primary"),
            (&["-DW=false", "-DSPEC"], "I<S>@4:19 from=explicit"),
        ] {
            let text = dump(&dir, level, flags, source);
            for of in ["sat:C0", "sat:C1", "sat:C2", "sat:C3"] {
                assert_eq!(key(&text, of).1, [class], "{of}, level {level}, {flags:?}\n{text}");
            }
        }
    }
}

/// The key that asks about `Q<X>` lists it, wherever it stands: the alias
/// whose type calls a function that asks, or a key that the alias delegates
/// to. An alias for a class has the same answer, `A<X>`, whatever that class
/// is made of: the class's base clause has the line, and that is the key of
/// a reader of its size.
#[test]
fn an_alias_leads_to_the_key_that_asks() {
    let dir = scratch("class-reads-asks");
    let bound = "using Z = int[A<T> ? 1 : 2];";
    let member = "using Z = int[A<T>::v ? 1 : 2];";
    for (first, alias, size, of, leads) in [
        (
            "template <class T> auto A(T *) -> int (*)[__is_empty(Q<T>) ? 1 : 2];",
            "using Z = decltype(A((T *)nullptr));",
            "sizeof(*(R)nullptr) / sizeof(int)",
            "alias:Z",
            false,
        ),
        (
            "template <class T> constexpr bool A = __is_empty(Q<T>);",
            bound,
            "sizeof(R) / sizeof(int)",
            "var-init:A",
            true,
        ),
        (
            "template <class T> struct A { static constexpr bool v = __is_empty(Q<T>); };",
            member,
            "sizeof(R) / sizeof(int)",
            "var-init:A::v",
            true,
        ),
        (
            "template <class T, bool b = __is_empty(Q<T>)> struct A { static constexpr bool v = b; };",
            member,
            "sizeof(R) / sizeof(int)",
            "default:A",
            true,
        ),
        (
            "template <bool b> struct B { char c[b ? 1 : 2]; }; \
             template <class T> struct A : B<__is_empty(Q<T>)> { };",
            "using Z = A<T>;",
            "sizeof(R)",
            "base-clause:A",
            false,
        ),
    ] {
        let source = format!(
            "struct X {{ int v; }};\ntemplate <class T> struct Q {{ }};\n#ifdef SPEC\n\
             template <> struct Q<X> {{ int y; }};\n#endif\n{first}\n\
             template <class T> {alias}\nusing R = Z<X>;\nstatic_assert({size} == W);\n"
        );
        for level in ["22", "19"] {
            for (flags, class) in [
                (&["-DW=1"][..], "Q<X>@2:27 from=primary"),
                (&["-DW=2", "-DSPEC"], "Q<X>@4:20 from=explicit"),
            ] {
                let text = dump(&dir, level, flags, &source);
                let at = format!("{of}, level {level}, {flags:?}\n{source}{text}");
                assert_eq!(key(&text, of), (true, vec![class]), "{at}");
                // The keys that list `Q<X>` are this one alone.
                let lists = |l: &&str| l.starts_with("keys ") && l.contains(" reads-class=Q<X>@");
                assert_eq!(text.lines().filter(lists).count(), 1, "{at}");
                assert!(key(&text, "alias:Z").0, "{at}");
                let edge = format!(" delegation={of}@");
                let delegates =
                    text.lines().any(|l| l.starts_with("keys  key=alias:Z@") && l.contains(&edge));
                assert_eq!(delegates, leads, "{at}");
            }
        }
    }
}

/// The four ways a unit gets the declarations of a header, and the dump of
/// `more` behind each: written in the same file, from a restored PCH, from a
/// module that is read again and from the declaration image of a module.
fn carriers(
    dir: &Path,
    level: &str,
    spec: bool,
    header: &str,
    more: &str,
) -> [(String, String); 4] {
    let flag: &[&str] = if spec { &["-DSPEC"] } else { &[] };
    let write = |name: &str, text: String| std::fs::write(dir.join(name), text).unwrap();
    write("one.cpp", format!("{header}{more}"));
    write("h.h", header.to_owned());
    write("m.cppm", format!("export module m;\nexport {{\n{header}}}\n"));
    write("use.cpp", more.to_owned());
    write("import.cpp", format!("import m;\n{more}"));
    let build = |args: &[&str]| {
        let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .current_dir(dir)
            .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fkiln-written-ref-keys"])
            .arg(format!("-fclang-compat={level}"))
            .args(flag)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}\n{}", String::from_utf8_lossy(&out.stderr));
    };
    build(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
    build(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let load = |extra: &[&str], file: &str, note: &str| {
        let (text, notes) = run(dir, level, &[flag, &["-v"], extra].concat(), file);
        assert!(notes.contains(note), "{extra:?}: {notes}");
        text
    };
    let pch = ["-fkiln-pch-snapshot=load", "-include-pch", "h.pch"];
    let image = ["-fkiln-bmi-image", "-fmodule-file=m=m.pcm"];
    [
        ("text".to_owned(), load(&[], "one.cpp", "")),
        ("PCH".to_owned(), load(&pch, "use.cpp", "snapshot matches; restoring it")),
        ("module".to_owned(), load(&["-fmodule-file=m=m.pcm"], "import.cpp", "")),
        ("image".to_owned(), load(&image, "import.cpp", "from its declaration image")),
    ]
}

/// What the lists of the dump say that the key `of` leads to: the classes on
/// its list and on those of the keys it relies on, and what their
/// declarations and members list, each without the place and with the word
/// for the definition it has.
fn leads(text: &str, of: &str) -> Vec<String> {
    fn bare(name: &str) -> String {
        name.split_once('@').map_or(name.to_owned(), |(class, rest)| {
            let from = rest.split_once(" from=").map_or("", |(_, from)| from);
            let from = if from.starts_with("partial") { "partial" } else { from };
            format!("{class} {from}")
        })
    }
    let mut keys = vec![format!("keys  key={of}@")];
    let mut out: Vec<String> = Vec::new();
    let mut classes: Vec<&str> = Vec::new();
    let mut seen = 0;
    while seen < keys.len() {
        for line in text.lines().filter(|l| l.starts_with(&keys[seen])) {
            if let Some((_, class)) = line.split_once(" reads-class=") {
                classes.push(class);
            } else if let Some((_, key)) = line.split_once(" delegation=") {
                keys.push(format!("keys  key={key} "));
            }
        }
        seen += 1;
    }
    while let Some(class) = classes.pop() {
        if out.contains(&bare(class)) {
            continue;
        }
        out.push(bare(class));
        let name = class.split('@').next().unwrap();
        for line in text.lines() {
            let Some((reader, read)) = line
                .strip_prefix("reads-class  in=")
                .and_then(|l| Some((l.split('@').next()?, l.split_once(" class=")?.1)))
            else {
                continue;
            };
            if reader == name || reader.strip_prefix(name).is_some_and(|m| m.starts_with("::")) {
                classes.push(read);
            }
        }
    }
    out.sort();
    out
}

/// An explicit specialization changes the answer of a certified key: in every
/// carrier the lists behind the key show it. Two of the programs are keys
/// that a rule over the constraint charged before: the match that `AP`
/// selects depends on the base of `D6`, and the one that `AP2C` and `AFC`
/// select on the member of `WrapC`. `IsClass` asks about a class that no
/// template makes and whose own definition has a miss, which the question
/// does not read. `Elem` names a member of a specialization that the module
/// made, whose declaration read another class, once itself and once through
/// an alias. The lists are the same in every carrier.
#[test]
fn a_flip_shows_on_the_key_in_every_carrier() {
    const COMMON: &str = "template <class T, T V> struct IC { static constexpr T value = V; };\n\
        template <bool B, class A, class B2> struct Pick { using type = A; };\n\
        template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };\n\
        struct Meta {};\nstruct Other {};\n\
        template <bool B, class T> struct EI {};\n\
        template <class T> struct EI<true, T> { using type = T; };\n\
        template <class U> concept Cw = __is_base_of(Meta, typename U::type);\n";
    let base = "#ifdef SPEC\ntemplate <> struct Pick<true, Meta, Other> { using type = Other; };\n#endif\n\
        struct D6 : Pick<true, Meta, Other>::type {};\n\
        template <class U> struct Wrap { using type = D6; };\n\
        template <class T, class = void> struct PS { static constexpr int value = 2; };\n\
        template <class T> struct PS<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };\n";
    let member = "template <class U> struct WrapC { using type = Meta; };\n\
        #ifdef SPEC\ntemplate <> struct WrapC<int> { using type = Other; };\n#endif\n\
        template <class T, class = void> struct PXC { static constexpr int value = 2; };\n\
        template <class T> struct PXC<T, typename EI<Cw<WrapC<T>>, void>::type> { static constexpr int value = 1; };\n\
        template <class T, class = void> struct PFC { static constexpr int value = 2; };\n\
        template <class T> struct PFC<T, typename EI<Cw<WrapC<T>>, void>::type> { static constexpr int value = 1; };\n\
        template <class T> IC<int, PFC<T>::value> fdc(T);\n";
    let plain = "template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };\n\
        struct Miss : Pick<noexcept(W<long>()), Meta, Other>::type {};\n\
        template <class U> struct Wrap { using type = Miss; };\n\
        #ifdef SPEC\ntemplate <> struct Wrap<int> { using type = int; };\n#endif\n";
    let made = "template <class T> struct Wrap { using type = T; };\n\
        #ifdef SPEC\ntemplate <> struct Wrap<int> { using type = long; };\n#endif\n\
        template <class T> struct Match { };\n\
        template <class T> struct Match<T *> { using elem = typename Wrap<T>::type; };\n\
        inline Match<int *> made;\n";
    let named = made
        .replace(
            "struct Match { }",
            "using Of = typename Wrap<T>::type;\ntemplate <class T> struct Match { }",
        )
        .replace("elem = typename Wrap<T>::type", "elem = Of<T>");
    assert_ne!(named, made);
    let programs: [(&str, &str, &[(&str, &str, &str)]); 5] = [
        (
            base,
            "template <class T> using AP = IC<int, PS<T>::value>;\n\
             template <class T> using AW = IC<int, Cw<Wrap<T>> ? 1 : 2>;\n\
             static_assert(AP<int>::value == W && AW<int>::value == W);\n",
            &[
                ("alias:AP", "PS<int> partial", "PS<int> primary"),
                ("alias:AW", "Pick<true, Meta, Other> primary", "Pick<true, Meta, Other> explicit"),
                ("sat:Cw", "Pick<true, Meta, Other> primary", "Pick<true, Meta, Other> explicit"),
            ],
        ),
        (
            member,
            "template <class T> using AP2C = IC<int, PXC<T>::value>;\n\
             template <class T> using AFC = IC<int, decltype(fdc(T()))::value + 0>;\n\
             static_assert(AP2C<int>::value == W && AFC<int>::value == W);\n",
            &[
                ("alias:AP2C", "PXC<int> partial", "PXC<int> primary"),
                ("alias:AFC", "PFC<int> partial", "PFC<int> primary"),
                ("sat:Cw", "WrapC<int> primary", "WrapC<int> explicit"),
            ],
        ),
        (
            plain,
            "template <class T> using IsClass = IC<int, __is_class(typename Wrap<T>::type) ? 1 : 2>;\n\
             static_assert(IsClass<int>::value == W);\n",
            &[("alias:IsClass", "Wrap<int> primary", "Wrap<int> explicit")],
        ),
        (
            made,
            "template <class T> using Elem = typename Match<T>::elem;\n\
             static_assert(sizeof(Elem<int *>) == 4 * W);\n",
            &[("alias:Elem", "Wrap<int> primary", "Wrap<int> explicit")],
        ),
        (
            &named,
            "template <class T> using Elem = typename Match<T>::elem;\n\
             static_assert(sizeof(Elem<int *>) == 4 * W);\n",
            &[("alias:Elem", "Wrap<int> primary", "Wrap<int> explicit")],
        ),
    ];
    let dir = scratch("class-reads-flips");
    for (header, more, keys) in programs {
        let header = format!("{COMMON}{header}");
        for level in ["22", "19"] {
            for spec in [false, true] {
                let more = more.replace("== W", if spec { "== 2" } else { "== 1" });
                let more = more.replace("* W", if spec { "* 2" } else { "* 1" });
                let texts = carriers(&dir, level, spec, &header, &more);
                for (carrier, text) in &texts {
                    for &(of, before, after) in keys {
                        let at = format!("{carrier}, level {level}, {spec}, {of}\n{text}");
                        assert!(key(text, of).0, "{at}");
                        let (is, was) = if spec { (after, before) } else { (before, after) };
                        let lists = leads(text, of);
                        assert_eq!(lists, leads(&texts[0].1, of), "{at}");
                        assert!(lists.iter().any(|l| l == is), "{lists:?}\n{at}");
                        assert!(!lists.iter().any(|l| l == was), "{lists:?}\n{at}");
                    }
                }
            }
        }
    }
}
