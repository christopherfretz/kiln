//! Selection coverage across redeclarations ([temp.over.link], [temp.res.general]).
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Output};

use scratch::scratch;

const TWINS: &str = "namespace legacy {
struct X {};
constexpr bool operator==(X, X) { return true; }
template<class T> bool test(T) requires (T{} == T{});
template<class T> bool test(T) requires (T{} == T{}) { return true; }
#ifdef INSTANTIATE
bool b = test(X{});
#endif
}
";

fn kiln(dir: &Path, args: &[&str]) -> Output {
    Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .arg("-std=c++20")
        .args(args)
        .output()
        .unwrap()
}

fn section(output: &str, position: &str) -> Vec<String> {
    let header = format!("coverage  {position}  ");
    output.lines().filter_map(|line| line.strip_prefix(&header).map(str::to_owned)).collect()
}

fn positions(source: &str, name: &str) -> Vec<String> {
    source
        .lines()
        .enumerate()
        .flat_map(|(line, text)| {
            text.match_indices(name).map(move |(col, _)| format!("{}:{}", line + 1, col + 1))
        })
        .collect()
}

const PARTS: &[(&str, &str, &str, &str)] = &[
    (
        "head",
        "template<class T> requires (T::enabled) void f();\n\
         template<class T> requires (T::enabled) void f() {}\n",
        "enabled",
        "Constraint[0]",
    ),
    (
        "type_constraint",
        "template<class T, class U> concept C = true;\n\
         template<class T, C<typename T::associated> U> void f();\n\
         template<class T, C<typename T::associated> U> void f() {}\n",
        "associated",
        "Constraint[0]",
    ),
    (
        "nttp_type",
        "template<class T, typename T::associated N> void f();\n\
         template<class T, typename T::associated N> void f() {}\n",
        "associated",
        "NttpType[1]",
    ),
    (
        "signature_return",
        "template<class T> auto f(T) -> typename T::returned;\n\
         template<class T> auto f(T) -> typename T::returned { return {}; }\n",
        "returned",
        "ReturnType[0]",
    ),
    (
        "signature_parameter",
        "template<class T> void f(typename T::parameter x);\n\
         template<class T> void f(typename T::parameter y) {}\n",
        "parameter",
        "ParamType[0]",
    ),
    (
        "member_template_head",
        "template<class T> struct X {\n\
           template<class U> requires (U::enabled) void f();\n\
         };\n\
         template<class T> template<class U> requires (U::enabled) void X<T>::f() {}\n",
        "enabled",
        "Constraint[0]",
    ),
    (
        "class_head",
        "struct Yes { static constexpr bool ready = true; };\n\
         template<class T> requires (T::ready) struct C;\n\
         C<Yes>* before;\n\
         template<class T> requires (T::ready) struct C {};\n\
         C<Yes> after;\n",
        "ready)",
        "Constraint[0]",
    ),
    (
        "declared_only",
        "struct T { using result = int; };\n\
         template<class U> typename U::result f(U);\n\
         template<class U> typename U::result f(U);\n\
         static_assert(sizeof(f(T{})) == sizeof(int));\n",
        "result f",
        "ReturnType[0]",
    ),
    (
        "signature_noexcept",
        "template<class T> void f() noexcept(T::safe);\n\
         template<class T> void f() noexcept(T::safe) {}\n",
        "safe",
        "Noexcept[0]",
    ),
    (
        "member_noexcept",
        "template<class T> struct X { void f() noexcept(T::safe); };\n\
         template<class T> void X<T>::f() noexcept(T::safe) {}\n",
        "safe",
        "Noexcept[0]",
    ),
    (
        "member_constraint",
        "template<class T> struct X { void f() requires (T::enabled); };\n\
         template<class T> void X<T>::f() requires (T::enabled) {}\n",
        "enabled",
        "Constraint[0]",
    ),
    (
        "member_parameter",
        "template<class T> struct X { void f(typename T::parameter p); };\n\
         template<class T> void X<T>::f(typename T::parameter q) {}\n",
        "parameter",
        "ParamType[0]",
    ),
    (
        "declared_type",
        "template<class T> extern typename T::valuetype v;\n\
         template<class T> typename T::valuetype v{};\n",
        "valuetype",
        "DeclType[0]",
    ),
    (
        "enum_base",
        "template<class T> struct E { enum class Z : typename T::base; };\n\
         template<class T> enum class E<T>::Z : typename T::base { e };\n",
        "base",
        "EnumBase[0]",
    ),
    (
        "partial_arguments",
        "template<class T, class U> struct P {};\n\
         template<class T> struct P<T, typename T::associated>;\n\
         template<class T> struct P<T, typename T::associated> { void f(); };\n\
         template<class T> void P<T, typename T::associated>::f() {}\n",
        "associated",
        "Args[0]",
    ),
];

#[test]
fn written_parts_pair_by_their_individual_roots() {
    let dir = scratch("selection-coverage-parts");
    for &(case, source, name, part) in PARTS {
        let file = format!("{case}.cpp");
        std::fs::write(dir.join(&file), source).unwrap();
        let sites = positions(source, name);
        assert!(sites.len() >= 2);
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let out =
                kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", &file]);
            assert!(
                out.status.success(),
                "{compat} {case}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            for site in &sites {
                let lines = section(&dump, site);
                let expected = format!("complete part={part} twins=");
                let [line] = lines.as_slice() else { panic!("{compat} {case} {site}\n{dump}") };
                let (twins, _) = line
                    .strip_prefix(&expected)
                    .and_then(|l| l.split_once(" rows="))
                    .unwrap_or_else(|| panic!("{compat} {case} {site}\n{dump}"));
                let mut actual: Vec<_> = twins.split(',').collect();
                actual.sort_unstable();
                let mut expected: Vec<_> =
                    sites.iter().filter(|s| *s != site).map(String::as_str).collect();
                expected.sort_unstable();
                assert_eq!(actual, expected, "{compat} {case} {site}\n{dump}");
            }
        }
    }
}

#[test]
fn requires_clause_twins_share_satisfaction_rows() {
    let dir = scratch("selection-coverage-twins");
    std::fs::write(dir.join("twins.cpp"), TWINS).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (options, rows) in [(&[][..], 0), (&["-DINSTANTIATE"][..], 2)] {
            let mut args =
                vec![compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "twins.cpp"];
            args.extend_from_slice(options);
            let out = kiln(&dir, &args);
            assert!(
                out.status.success(),
                "{compat} {options:?}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            for (site, twin) in [("4:46", "5:46"), ("5:46", "4:46")] {
                assert_eq!(
                    section(&dump, site),
                    [format!("complete part=Constraint[0] twins={twin} rows={rows}")],
                    "{compat} {options:?}\n{dump}"
                );
            }
        }
    }
}

#[test]
fn changing_the_definition_time_found_set_opens_both_copies() {
    let dir = scratch("selection-coverage-found-set");
    std::fs::write(
        dir.join("found.cpp"),
        "long pick(long);\n\
         template<class T> auto sel(T t) -> decltype(pick(t));\n\
         int pick(int);\n\
         template<class T> auto sel(T t) -> decltype(pick(t)) { return pick(t); }\n",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "found.cpp"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for (site, twin) in [("2:45", "4:45"), ("4:45", "2:45")] {
            assert_eq!(
                section(&dump, site),
                [format!("incomplete(open-group(found@{twin}))")],
                "{compat}\n{dump}"
            );
        }
    }
}

#[test]
fn prefix_and_module_carry_the_twin_parts() {
    let dir = scratch("selection-coverage-carry");
    let (header, tail) =
        TWINS.split_once("template<class T> bool test(T) requires (T{} == T{}) {").unwrap();
    let main = format!(
        "namespace legacy {{\ntemplate<class T> bool test(T) requires (T{{}} == T{{}}) {{{tail}"
    );
    std::fs::write(dir.join("p.hpp"), format!("{header}}}\n")).unwrap();
    std::fs::write(dir.join("main.cpp"), main).unwrap();
    std::fs::write(dir.join("library.cppm"), format!("export module library;\nexport {TWINS}"))
        .unwrap();
    std::fs::write(
        dir.join("import.cpp"),
        "import library;\nbool b = legacy::test(legacy::X{});\n",
    )
    .unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (producer, pch) in
            [("-fkiln-written-ref-keys", "keys.pch"), ("-fkiln-written-refs", "plain.pch")]
        {
            let made = kiln(&dir, &[compat, producer, "-x", "c++-header", "p.hpp", "-o", pch]);
            assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
            let used = kiln(
                &dir,
                &[
                    compat,
                    "-v",
                    "-fsyntax-only",
                    "-fkiln-dump-selection-coverage",
                    "-DINSTANTIATE",
                    "-include-pch",
                    pch,
                    "main.cpp",
                ],
            );
            let diagnostic = String::from_utf8(used.stderr).unwrap();
            assert!(used.status.success(), "{diagnostic}");
            assert!(diagnostic.contains("matches; restoring it"), "{diagnostic}");
            let dump = String::from_utf8(used.stdout).unwrap();
            if pch == "keys.pch" {
                assert_eq!(
                    section(&dump, "2:46"),
                    ["complete part=Constraint[0] twins=p.hpp:4:46 rows=2"],
                    "{dump}"
                );
                assert_eq!(
                    section(&dump, "p.hpp:4:46"),
                    ["complete part=Constraint[0] twins=2:46 rows=2"],
                    "{dump}"
                );
            } else {
                assert_eq!(section(&dump, "2:46"), ["incomplete(open-group(no-region))"], "{dump}");
                assert_eq!(section(&dump, "p.hpp:4:46"), ["incomplete(unrecorded)"], "{dump}");
            }
        }

        let made = kiln(
            &dir,
            &[
                compat,
                "-fkiln-written-ref-keys",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "library.cppm",
                "-o",
                "library.pcm",
            ],
        );
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let used = kiln(
            &dir,
            &[
                compat,
                "-v",
                "-fsyntax-only",
                "-fkiln-dump-selection-coverage",
                "-fkiln-bmi-image",
                "-fmodule-file=library=library.pcm",
                "import.cpp",
            ],
        );
        let diagnostic = String::from_utf8(used.stderr).unwrap();
        assert!(used.status.success(), "{diagnostic}");
        assert!(
            diagnostic.contains("imported 'library' from its declaration image"),
            "{diagnostic}"
        );
        let dump = String::from_utf8(used.stdout).unwrap();
        for (site, twin) in [(5, 6), (6, 5)] {
            assert_eq!(
                section(&dump, &format!("library.cppm:{site}:46")),
                [format!("complete part=Constraint[0] twins=library.cppm:{twin}:46 rows=2")],
                "{dump}",
            );
        }
    }
}

#[test]
fn an_invalid_redeclaration_never_certifies() {
    let dir = scratch("selection-coverage-errors");
    let code = "template<class T> requires (T::v == 1) struct C;\n\
                template<class T> requires (T::v == 2) struct C {};\n";
    std::fs::write(dir.join("invalid.cpp"), code).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "invalid.cpp"]);
        assert!(!out.status.success(), "{compat} accepted mismatched constraints");
        let dump = String::from_utf8(out.stdout).unwrap();
        assert_eq!(section(&dump, "1:32"), ["incomplete(unit-errors)"], "{dump}");
    }
}
