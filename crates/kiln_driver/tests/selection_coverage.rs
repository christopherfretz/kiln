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
        "class_nttp_type",
        "template<class T, typename T::associated N> struct C;\n\
         template<class T, typename T::associated N> struct C {};\n",
        "associated",
        "NttpType[1]",
    ),
    (
        "var_nttp_type",
        "template<class T, typename T::associated N> extern int v;\n\
         template<class T, typename T::associated N> int v = 1;\n",
        "associated",
        "NttpType[1]",
    ),
    (
        "class_ttp_params",
        "template<class T, template<typename T::associated> class TT> struct C;\n\
         template<class T, template<typename T::associated> class TT> struct C {};\n",
        "associated",
        "TtpParams[1]",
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
         struct Also { static constexpr bool ready = true; };\n\
         template<class T> requires (T::ready) struct C;\n\
         C<Yes>* before;\n\
         template<class T> requires (T::ready) struct C {};\n\
         C<Also> after;\n",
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
        "member_return",
        "template<class T> struct X { typename T::returned f(); };\n\
         template<class T> typename T::returned X<T>::f() { return {}; }\n",
        "returned",
        "ReturnType[0]",
    ),
    (
        "declared_type",
        "template<class T> extern typename T::valuetype v;\n\
         template<class T> typename T::valuetype v{};\n",
        "valuetype",
        "DeclType[0]",
    ),
    (
        "static_data_member",
        "template<class T> struct X { static typename T::valuetype v; };\n\
         template<class T> typename T::valuetype X<T>::v{};\n",
        "valuetype",
        "DeclType[0]",
    ),
    (
        "friend_redecl_plain_class",
        "template<class T> auto f(T) -> typename T::returned;\n\
         struct S { template<class T> friend auto f(T) -> typename T::returned; };\n\
         template<class T> auto f(T) -> typename T::returned { return {}; }\n",
        "returned",
        "ReturnType[0]",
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
            let spliced = matches!(
                case,
                "nttp_type" | "class_nttp_type" | "var_nttp_type" | "class_ttp_params"
            );
            let status =
                if spliced { "incomplete(uncovered(spliced-pattern))" } else { "complete" };
            for site in &sites {
                let lines = section(&dump, site);
                let expected = format!("{status} part={part} twins=");
                let [line] = lines.as_slice() else { panic!("{compat} {case} {site}\n{dump}") };
                let (twins, rows) = line
                    .strip_prefix(&expected)
                    .and_then(|l| l.split_once(" rows="))
                    .unwrap_or_else(|| panic!("{compat} {case} {site}\n{dump}"));
                let mut actual: Vec<_> = twins.split(',').collect();
                actual.sort_unstable();
                let mut expected: Vec<_> =
                    sites.iter().filter(|s| *s != site).map(String::as_str).collect();
                expected.sort_unstable();
                assert_eq!(actual, expected, "{compat} {case} {site}\n{dump}");
                if case == "class_head" {
                    assert!(rows.parse::<usize>().unwrap() >= 2, "{compat} {case} {site}\n{dump}");
                }
                if case == "declared_only" {
                    assert!(rows.parse::<usize>().unwrap() >= 1, "{compat} {case} {site}\n{dump}");
                }
            }
        }
    }
}

#[test]
fn nttp_twins_keep_open_accounts_of_the_writing_parameter() {
    let dir = scratch("selection-coverage-nttp-account");
    let source = "template<class T> struct Box : T {};\n\
         template<unsigned N> struct Value {};\n\
         template<class T, Value<sizeof(Box<typename T::member>)> V> struct C;\n\
         template<class T, Value<sizeof(Box<typename T::member>)> V> struct C {};\n\
         struct Result { struct member { int x; }; };\n\
         C<Result, Value<sizeof(Result::member)>{}> c;\n";
    std::fs::write(dir.join("nttp.cpp"), source).unwrap();
    let sites = positions(source, "member>)");
    assert_eq!(sites.len(), 2);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "nttp.cpp"]);
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for site in &sites {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            assert!(
                line.starts_with("incomplete(uncovered(spliced-pattern)) part=NttpType[1] twins="),
                "{line}"
            );
        }
        let refs_out = kiln(
            &dir,
            &[
                compat,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "nttp.cpp",
            ],
        );
        assert!(
            refs_out.status.success(),
            "{compat}\n{}",
            String::from_utf8_lossy(&refs_out.stderr)
        );
        let refs_dump = String::from_utf8(refs_out.stdout).unwrap();
        assert!(
            refs_dump.contains("key=nttp-type:") && refs_dump.contains("unaccounted=1"),
            "{refs_dump}"
        );
    }
}

#[test]
fn alias_redeclarations_share_the_first_type_ids_rows() {
    let dir = scratch("selection-coverage-alias");
    let source = "template<class T, typename T::associated N> using A = typename T::nested;\n\
         template<class T, typename T::associated N> using A = typename T::nested;\n\
         struct X { using associated = int; using nested = long; };\n\
         static_assert(sizeof(A<X, 4>) == sizeof(long));\n";
    std::fs::write(dir.join("alias.cpp"), source).unwrap();
    let sites = positions(source, "nested;");
    assert_eq!(sites.len(), 2);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "alias.cpp"]);
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for (site, twin) in [(&sites[0], &sites[1]), (&sites[1], &sites[0])] {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            let prefix = format!(
                "incomplete(uncovered(spliced-pattern)) part=AliasType[0] twins={twin} rows="
            );
            let rows = line.strip_prefix(&prefix).and_then(|r| r.parse::<usize>().ok());
            assert!(rows.is_some_and(|r| r > 0), "{compat} {site}\n{dump}");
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
    let tail = tail.replace("#ifdef INSTANTIATE\n", "").replace("#endif\n", "");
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

#[test]
fn changed_part_shape_and_friend_declaration_refuse() {
    let dir = scratch("selection-coverage-open-parts");
    let cases = [
        (
            "alias.cpp",
            "template<class T> using Id = T;\n\
             template<class T> struct C { Id<typename T::result> f(); };\n\
             template<class T> typename T::result C<T>::f() { return 0; }\n\
             struct X { using result = int; };\n\
             int use() { return C<X>{}.f(); }\n",
            "open-group(not-equivalent)",
        ),
        (
            "shape.cpp",
            "template<class T> struct C {\n\
             using Ptr = int*;\n\
             void f(typename T::result (*)(Ptr));\n\
             };\n\
             template<class T> void C<T>::f(typename T::result (*)(int*)) {}\n",
            "open-group(shape)",
        ),
        (
            "friend.cpp",
            "template<class T> struct S {\n\
             template<class U> friend typename U::result f(U);\n\
             };\n",
            "uncovered(friend-template-decl)",
        ),
    ];
    for (file, source, reason) in cases {
        std::fs::write(dir.join(file), source).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let out =
                kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", file]);
            assert!(
                out.status.success(),
                "{compat} {file}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            for site in positions(source, "::result") {
                let (line, col) = site.split_once(':').unwrap();
                let position = format!("{line}:{}", col.parse::<usize>().unwrap() + 2);
                let expected = format!("incomplete({reason})");
                assert!(
                    section(&dump, &position).iter().any(|l| l.starts_with(&expected)),
                    "{compat} {file} {position}\n{dump}"
                );
            }
        }
    }
}

#[test]
fn written_contract_predicates_pair() {
    let dir = scratch("selection-coverage-contracts");
    let source = "template<class T> void f() pre(T::valid);\n\
                  template<class T> void f() pre(T::valid) {}\n";
    std::fs::write(dir.join("contracts.cpp"), source).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[
                compat,
                "-std=c++26",
                "-fsyntax-only",
                "-fkiln-dump-selection-coverage",
                "contracts.cpp",
            ],
        );
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for (site, twin) in [("1:35", "2:35"), ("2:35", "1:35")] {
            assert_eq!(
                section(&dump, site),
                [format!("complete part=Contract[0] twins={twin} rows=0")],
                "{compat}\n{dump}"
            );
        }
    }
}

#[test]
fn an_entity_miss_covers_other_sites_and_its_holder() {
    use kiln_ast::written_refs::{CoverageGap, REF_DEPENDENT, SelectionCoverage};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("selection-coverage-miss");
    let source = "struct S { struct X { int m; }; };\n\
                  template<class T> int k(decltype([] { return requires(typename T::X p) { p.m; }; }()) = {}) {\n\
                    typename T::X o{};\n\
                    return o.m;\n\
                  }\n\
                  int r = k<S>();\n";
    let path = dir.join("miss.cpp");
    std::fs::write(&path, source).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for keys in [false, true] {
            let args =
                ["-std=c++20", "-fsyntax-only", compat, path.to_str().unwrap()].map(str::to_owned);
            let mut options = FrontEndOptions::default();
            options.written_refs = true;
            options.written_ref_keys = keys;
            let out = run_front_end("kiln++", &args, options, |fe| {
                let ast = fe.ast;
                let refs = &ast.written_refs;
                let index = refs.selection_coverage_index(ast, fe.sm);
                let (site, entry) = refs
                    .iter()
                    .find(|(_, row)| {
                        row.flags & REF_DEPENDENT != 0
                            && fe.sm.offset_of(row.range.lo).is_some_and(|(_, off)| {
                                off as usize == source.find("o.m").unwrap() + 2
                            })
                    })
                    .expect("dependent member in the body");
                let site = refs.selection_coverage(ast, &index, site);
                let holder = refs.holder_coverage(ast, &index, entry.enclosing.unwrap());
                if keys {
                    assert!(
                        matches!(site, SelectionCoverage::Incomplete(CoverageGap::Miss { .. })),
                        "{site:?}"
                    );
                    assert!(
                        matches!(holder, SelectionCoverage::Incomplete(CoverageGap::Miss { .. })),
                        "{holder:?}"
                    );
                } else {
                    let off = SelectionCoverage::Incomplete(CoverageGap::KeysOff);
                    assert_eq!((site, holder), (off, off));
                }
            })
            .unwrap();
            assert!(out.value.is_some(), "{out:?}");
        }
    }
}

#[test]
fn equivalent_copies_keep_the_same_selection_when_a_candidate_changes() {
    let dir = scratch("selection-coverage-flip");
    let source = "namespace n {\n\
                  struct X {};\n\
                  constexpr int pick(X, long) { return 1; }\n\
                  #ifdef FLIP\n\
                  constexpr int pick(X, int) { return 2; }\n\
                  #endif\n\
                  template<class T> constexpr int test(T t) requires (pick(t, 0) == 1);\n\
                  template<class T> constexpr int test(T u) requires (pick(u, 0) == 1) { return 1; }\n\
                  constexpr int test(...) { return 2; }\n\
                  }\n\
                  #ifdef FLIP\n\
                  static_assert(n::test(n::X{}) == 2);\n\
                  #else\n\
                  static_assert(n::test(n::X{}) == 1);\n\
                  #endif\n";
    std::fs::write(dir.join("flip.cpp"), source).unwrap();
    for (compat, clang) in
        [("-fclang-compat=19", "clang++-19"), ("-fclang-compat=22", "clang++-22")]
    {
        for flip in [false, true] {
            let mut args = vec!["-std=c++20", "-fsyntax-only", "flip.cpp"];
            if flip {
                args.push("-DFLIP");
            }
            match Command::new(clang).current_dir(&dir).args(&args).output() {
                Ok(result) => assert!(
                    result.status.success(),
                    "{clang}\n{}",
                    String::from_utf8_lossy(&result.stderr)
                ),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => panic!("{clang}: {err}"),
            }
            args.extend([compat, "-fkiln-dump-selection-coverage"]);
            let out = kiln(&dir, &args);
            assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
            let dump = String::from_utf8(out.stdout).unwrap();
            let sites =
                [positions(source, "pick(t,")[0].clone(), positions(source, "pick(u,")[0].clone()];
            for (site, twin) in [(&sites[0], &sites[1]), (&sites[1], &sites[0])] {
                let expected = format!("complete part=Constraint[0] twins={twin} rows=");
                assert!(
                    section(&dump, site).iter().any(|row| row.starts_with(&expected)),
                    "{compat}\n{dump}"
                );
            }
        }
    }
}

// [temp.param], [dcl.fct.default], [class.mem.general]/7.
#[test]
fn defaults_remain_their_writing_declarations_parts() {
    let dir = scratch("selection-defaults");
    std::fs::write(
        dir.join("defaults.cpp"),
        "template<class T, class U = typename T::type> struct C;
         template<class T, class U> struct C {};
         template<class T> struct D { void f(int n = T::value()); };
         template<class T> void D<T>::f(int n) {}
         template<class T> void g(int n = T::value());
         template<class T> void g(int n) {}
",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let output = kiln(
            &dir,
            &[
                compat,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-selection-coverage",
                "defaults.cpp",
            ],
        );
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let dump = String::from_utf8(output.stdout).unwrap();
        assert!(
            dump.contains("incomplete(uncovered(spliced-pattern)) part=DefaultArg[0]"),
            "{dump}"
        );
        assert_eq!(dump.matches("complete part=FunctionDefault[0]").count(), 2, "{dump}");
    }
}

// [temp.friend], [temp.alias]. Depth-adjusting the friend signature uses
// a quiet alias expansion. A later use records its own concrete selection.
#[test]
fn quiet_friend_comparison_does_not_hide_later_alias_rows() {
    let dir = scratch("selection-quiet-alias");
    std::fs::write(
        dir.join("friend.cpp"),
        "template<class T> using Alias = typename T::type;
         template<class T> auto f(T) -> Alias<T>;
         template<class> struct Friend {
             template<class T> friend auto f(T) -> Alias<T>;
         };
         struct Item { using type = int; };
         template<class T> auto f(T) -> Alias<T> { return 7; }
         static_assert(sizeof(Friend<int>) == 1);
         int main() { return f(Item{}) == 7 ? 0 : 1; }
",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let output = kiln(
            &dir,
            &[
                compat,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "friend.cpp",
            ],
        );
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let dump = String::from_utf8(output.stdout).unwrap();
        assert!(dump.contains("key=alias:Alias@1:25<Item> rows=1 unaccounted=0"), "{dump}");
    }
}

#[test]
fn holder_coverage_tracks_closed_and_open_groups() {
    use kiln_ast::written_refs::{CoverageGap, OpenWhy, REF_DEPENDENT, SelectionCoverage};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("selection-coverage-holder");
    let closed_path = dir.join("closed.cpp");
    std::fs::write(&closed_path, TWINS).unwrap();
    let open_src = "long pick(long);\n\
         template<class T> auto sel(T t) -> decltype(pick(t));\n\
         int pick(int);\n\
         template<class T> auto sel(T t) -> decltype(pick(t)) { return pick(t); }\n";
    let open_path = dir.join("open.cpp");
    std::fs::write(&open_path, open_src).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let mut options = FrontEndOptions::default();
        options.written_refs = true;
        options.written_ref_keys = true;

        let args =
            ["-std=c++20", "-fsyntax-only", compat, "-DINSTANTIATE", closed_path.to_str().unwrap()]
                .map(str::to_owned);
        let out = run_front_end("kiln++", &args, options.clone(), |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let ix = refs.selection_coverage_index(ast, fe.sm);
            let owner = refs
                .iter()
                .find_map(|(_, row)| (row.flags & REF_DEPENDENT != 0).then_some(row.enclosing?))
                .expect("dependent site in TWINS");
            assert_eq!(refs.holder_coverage(ast, &ix, owner), SelectionCoverage::Complete);
        })
        .unwrap();
        assert!(out.value.is_some(), "{out:?}");

        let args =
            ["-std=c++20", "-fsyntax-only", compat, open_path.to_str().unwrap()].map(str::to_owned);
        let out = run_front_end("kiln++", &args, options, |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let ix = refs.selection_coverage_index(ast, fe.sm);
            let owner = refs
                .iter()
                .find_map(|(_, row)| (row.flags & REF_DEPENDENT != 0).then_some(row.enclosing?))
                .expect("dependent site in open.cpp");
            assert!(
                matches!(
                    refs.holder_coverage(ast, &ix, owner),
                    SelectionCoverage::Incomplete(CoverageGap::OpenGroup {
                        why: OpenWhy::Found { .. },
                        ..
                    })
                ),
                "{:?}",
                refs.holder_coverage(ast, &ix, owner)
            );
        })
        .unwrap();
        assert!(out.value.is_some(), "{out:?}");
    }
}

#[test]
fn alias_collapsed_twins_stay_open() {
    let dir = scratch("selection-coverage-alias-collapse");
    let cases = [
        (
            "free_requires.cpp",
            "template<class> using Void = void;\n\
             template<class> constexpr bool C = true;\n\
             template<class T> void f(T) requires C<Void<typename T::a>>;\n\
             template<class T> void f(T) requires C<Void<typename T::b>> {}\n\
             struct S { using a = int; using b = int; };\n\
             void use() { f(S{}); }\n",
        ),
        (
            "member_requires.cpp",
            "template<class> using Void = void;\n\
             template<class> constexpr bool C = true;\n\
             template<class T> struct M {\n\
                 void g() requires C<Void<typename T::a>>;\n\
             };\n\
             template<class T> void M<T>::g() requires C<Void<typename T::b>> {}\n\
             struct S { using a = int; using b = int; };\n\
             void use() { M<S>{}.g(); }\n",
        ),
        (
            "noexcept_clause.cpp",
            "template<class> using Void = void;\n\
             template<class> constexpr bool C = true;\n\
             template<class T> void h(T) noexcept(C<Void<typename T::a>>);\n\
             template<class T> void h(T) noexcept(C<Void<typename T::b>>) {}\n\
             struct S { using a = int; using b = int; };\n\
             void use() { h(S{}); }\n",
        ),
    ];
    for (file, source) in cases {
        std::fs::write(dir.join(file), source).unwrap();
        let a_pos = positions(source, "T::a");
        let b_pos = positions(source, "T::b");
        assert_eq!((a_pos.len(), b_pos.len()), (1, 1), "{file}");
        let shift = |pos: &str| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("{line}:{}", col.parse::<usize>().unwrap() + 3)
        };
        let sites = [shift(&a_pos[0]), shift(&b_pos[0])];
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let out =
                kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", file]);
            assert!(
                out.status.success(),
                "{compat} {file}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            for site in &sites {
                assert_eq!(
                    section(&dump, site),
                    ["incomplete(open-group(not-equivalent))"],
                    "{compat} {file} {site}\n{dump}"
                );
            }
        }
    }
}

#[test]
fn module_image_type_patterns_report_uncovered() {
    let dir = scratch("selection-coverage-module-image");
    let lib = "export module lib;\n\
               export template<class, class, class> struct P {};\n\
               export template<class, class> struct P2 {};\n\
               export template<class U> void fp(P<typename U::Z, typename U::Z, typename U::Z>) {}\n\
               export template<class T> struct Box {\n\
                   void m(P2<typename T::Z, typename T::Z>) {}\n\
               };\n\
               export template<class U> P2<typename U::Z, typename U::Z> vt{};\n";
    let use_src = "import lib;\n\
                   struct S { using Z = int; };\n\
                   void run() {\n\
                       fp<S>({});\n\
                       Box<S>{}.m({});\n\
                       (void)vt<S>;\n\
                   }\n";
    std::fs::write(dir.join("lib.cppm"), lib).unwrap();
    std::fs::write(dir.join("use.cpp"), use_src).unwrap();
    let sites: Vec<String> = positions(lib, "::Z")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("lib.cppm:{line}:{}", col.parse::<usize>().unwrap() + 2)
        })
        .collect();
    assert_eq!(sites.len(), 7);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let made = kiln(
            &dir,
            &[
                compat,
                "-fkiln-written-ref-keys",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "lib.cppm",
                "-o",
                "lib.pcm",
            ],
        );
        assert!(made.status.success(), "{compat}\n{}", String::from_utf8_lossy(&made.stderr));
        let used = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .current_dir(&dir)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .arg("-std=c++20")
            .args([
                compat,
                "-v",
                "-fsyntax-only",
                "-fkiln-dump-selection-coverage",
                "-fkiln-bmi-image",
                "-fmodule-file=lib=lib.pcm",
                "use.cpp",
            ])
            .output()
            .unwrap();
        let diagnostic = String::from_utf8(used.stderr).unwrap();
        assert!(used.status.success(), "{compat}\n{diagnostic}");
        assert!(
            diagnostic.contains("imported 'lib' from its declaration image"),
            "{compat}\n{diagnostic}"
        );
        let dump = String::from_utf8(used.stdout).unwrap();
        for site in &sites {
            let lines = section(&dump, site);
            assert!(
                !lines.is_empty()
                    && lines
                        .iter()
                        .all(|l| l.starts_with("incomplete(uncovered(module-image-pattern))")),
                "{compat} {site}\n{dump}"
            );
        }
    }
}

#[test]
fn holder_coverage_sees_site_miss_on_parm_and_constructor() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{CoverageGap, REF_DEPENDENT, SelectionCoverage};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("selection-coverage-holder-site-miss");
    let source = "namespace n { struct S { using X = int; }; }\n\
                  template<class T> struct Outer {\n\
                      template<class U> struct Inner {\n\
                          Inner(U, typename T::X) {}\n\
                      };\n\
                  };\n\
                  Outer<n::S>::Inner i(42, 7);\n";
    let path = dir.join("site_miss.cpp");
    std::fs::write(&path, source).unwrap();
    let x_offset = source.find("T::X").unwrap() + 3;
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let args =
            ["-std=c++20", "-fsyntax-only", compat, path.to_str().unwrap()].map(str::to_owned);
        let mut options = FrontEndOptions::default();
        options.written_refs = true;
        options.written_ref_keys = true;
        let out = run_front_end("kiln++", &args, options, |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let ix = refs.selection_coverage_index(ast, fe.sm);
            let (site, entry) = refs
                .iter()
                .find(|(_, row)| {
                    row.flags & REF_DEPENDENT != 0
                        && fe
                            .sm
                            .offset_of(row.range.lo)
                            .is_some_and(|(_, off)| off as usize == x_offset)
                })
                .expect("dependent X in Inner constructor parameter");
            let parm = entry.enclosing.expect("parameter enclosing X");
            assert_eq!(ast.decls.get(parm).kind(), DeclKind::ParmVar);
            let ctor = ast.decls.get(parm).ctx().expect("constructor context");
            assert_eq!(ast.decls.get(ctor).kind(), DeclKind::CXXConstructor);

            let site_cov = refs.selection_coverage(ast, &ix, site);
            let parm_cov = refs.holder_coverage(ast, &ix, parm);
            let ctor_cov = refs.holder_coverage(ast, &ix, ctor);
            assert!(
                matches!(site_cov, SelectionCoverage::Incomplete(CoverageGap::Miss { .. })),
                "{compat} site={site_cov:?}"
            );
            assert!(
                matches!(parm_cov, SelectionCoverage::Incomplete(CoverageGap::Miss { .. })),
                "{compat} parm={parm_cov:?}"
            );
            assert!(
                matches!(ctor_cov, SelectionCoverage::Incomplete(CoverageGap::Miss { .. })),
                "{compat} ctor={ctor_cov:?}"
            );
        })
        .unwrap();
        assert!(out.value.is_some(), "{out:?}");
    }
}

#[test]
fn member_partial_spec_requires_clause_is_classified() {
    let dir = scratch("selection-coverage-member-partial-req");
    let source = "template<class A, class B> inline constexpr bool same_v = false;\n\
                  template<class A> inline constexpr bool same_v<A, A> = true;\n\
                  template<class T> class Outer;\n\
                  template<class T> class Outer {\n\
                      template<class, class> struct Impl {};\n\
                      template<class A, class B> requires (!same_v<A, B>)\n\
                      struct Impl<A*, B> {};\n\
                  };\n\
                  Outer<int> o;\n";
    std::fs::write(dir.join("member_partial.cpp"), source).unwrap();
    let sites = positions(source, "!same_v<A, B>");
    assert_eq!(sites.len(), 1);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for std_flag in ["-std=c++20", "-std=c++23"] {
            let out = kiln(
                &dir,
                &[
                    compat,
                    std_flag,
                    "-fsyntax-only",
                    "-fkiln-dump-selection-coverage",
                    "member_partial.cpp",
                ],
            );
            assert!(
                out.status.success(),
                "{compat} {std_flag}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            let lines = section(&dump, &sites[0]);
            assert!(
                lines.iter().any(|l| l.starts_with("complete part=Constraint[0]")),
                "{compat} {std_flag} {}\n{dump}",
                sites[0]
            );
        }
    }
}

#[test]
fn discarded_alias_arguments_without_rows_refuse() {
    let dir = scratch("selection-coverage-discarded-alias");
    let source = "template<class> using Void = void;\n\
                  template<class> constexpr bool T1 = false;\n\
                  template<class> constexpr int N1 = 1;\n\
                  template<class T> void f1() noexcept(T1<Void<typename T::a>>) {}\n\
                  template<class T> void f3() { static_assert(!T1<Void<typename T::a>>); }\n\
                  template<class T> constexpr bool v4 = T1<Void<typename T::a>>;\n\
                  template<class T> struct C5 { static constexpr bool v = T1<Void<typename T::a>>; };\n\
                  template<class T, bool B = T1<Void<typename T::a>>> struct C6 {};\n\
                  template<class T> struct C7 : C6<Void<typename T::a>*, false> {};\n\
                  template<class T> struct C8 {\n\
                      template<class U> explicit(T1<Void<typename U::a>>) C8(U) {}\n\
                      template<class U> void m(U) noexcept(T1<Void<typename U::a>>) {}\n\
                      int arr[N1<Void<typename T::a>>];\n\
                  };\n\
                  struct S { using a = int; };\n\
                  void run() {\n\
                      f1<S>();\n\
                      f3<S>();\n\
                      (void)v4<S>;\n\
                      (void)C5<S>::v;\n\
                      C6<S> c6;\n\
                      C7<S> c7;\n\
                      C8<S> c8(S{});\n\
                      c8.m(S{});\n\
                      (void)c6; (void)c7; (void)c8.arr[0];\n\
                  }\n";
    std::fs::write(dir.join("discarded.cpp"), source).unwrap();
    let sites: Vec<(usize, String)> = positions(source, "::a")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            let line_num = line.parse::<usize>().unwrap();
            (line_num, format!("{line_num}:{}", col.parse::<usize>().unwrap() + 2))
        })
        .collect();
    assert_eq!(sites.len(), 9);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "discarded.cpp"],
        );
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for (_, site) in &sites {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            assert!(
                line.starts_with("incomplete(uncovered(discarded-alias-arg))"),
                "{compat} {site}: {line}\n{dump}"
            );
        }
    }
}

#[test]
fn partially_discarding_alias_declaration_nodes_refuse() {
    let dir = scratch("selection-coverage-partial-discard-alias");
    let source = "template<class A, class B> using First = A;\n\
                  template<class> constexpr bool T1 = false;\n\
                  template<class> struct Box {};\n\
                  struct X { using a = int; };\n\
                  template<class T> void h1(T) noexcept(T1<First<int, void(typename T::a)>>) {}\n\
                  template<class T> void h2(T) noexcept(T1<First<int, int (*)(typename T::a)>>) {}\n\
                  template<class T> void h3(T) noexcept(T1<First<int, Box<void(typename T::a)>>>) {}\n\
                  template<class T> void h4(T) { static_assert(!T1<First<int, void(typename T::a)>>); }\n\
                  template<class T> constexpr bool v5 = T1<First<int, void(typename T::a)>>;\n\
                  template<class T> void h6(T) noexcept(T1<First<int, typename T::a*>>) {}\n\
                  void u() { h1(X{}); h2(X{}); h3(X{}); h4(X{}); (void)v5<X>; h6(X{}); }\n";
    std::fs::write(dir.join("first.cpp"), source).unwrap();
    let discarded_sites: Vec<String> = positions(source, "T::a")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("{line}:{}", col.parse::<usize>().unwrap() + 3)
        })
        .collect();
    assert_eq!(discarded_sites.len(), 6);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "first.cpp"]);
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for site in &discarded_sites {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            assert!(
                line.starts_with("incomplete(uncovered(discarded-alias-arg))"),
                "{compat} {site}: {line}\n{dump}"
            );
        }
    }
}

#[test]
fn opaque_arg_lists_with_comparisons_and_macros_refuse() {
    let dir = scratch("selection-coverage-opaque-lt-macro");
    let cmp_src = "template<bool> struct Sel {};\n\
                   template<bool C, class B = void> using G = Sel<C>;\n\
                   template<bool C, class... B> using GP = Sel<C>;\n\
                   template<class> constexpr bool T1 = false;\n\
                   struct X { using a = int; };\n\
                   template<class T> void l1(T) noexcept(T1<G<1 < 2, void(typename T::a)>>) {}\n\
                   template<class T> void l2(T) noexcept(T1<G<1 < 2, typename T::a*>>) {}\n\
                   template<class T> void l3(T) noexcept(T1<GP<1 < 2, typename T::a*>>) {}\n\
                   template<class T> void l4(T) { static_assert(!T1<G<1 < 2, typename T::a>>); }\n\
                   void u() { l1(X{}); l2(X{}); l3(X{}); l4(X{}); }\n";
    let mac_src = "template<class A, class B> using First = A;\n\
                   template<class> constexpr bool T1 = false;\n\
                   struct X { using a = int; };\n\
                   #define APPLY(F) T1<F<int, void(typename T::a)>>\n\
                   #define APPLY2(F) T1<F<int, typename T::a*>>\n\
                   template<class T> void m1(T) noexcept(APPLY(First)) {}\n\
                   template<class T> void m2(T) noexcept(APPLY2(First)) {}\n\
                   void u() { m1(X{}); m2(X{}); }\n";
    std::fs::write(dir.join("cmp.cpp"), cmp_src).unwrap();
    std::fs::write(dir.join("macro.cpp"), mac_src).unwrap();
    let cmp_sites: Vec<String> = positions(cmp_src, "T::a")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("{line}:{}", col.parse::<usize>().unwrap() + 3)
        })
        .collect();
    assert_eq!(cmp_sites.len(), 4);
    let mac_sites: Vec<String> = positions(mac_src, "T::a")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("{line}:{}", col.parse::<usize>().unwrap() + 3)
        })
        .collect();
    assert_eq!(mac_sites.len(), 2);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (file, sites) in [("cmp.cpp", &cmp_sites), ("macro.cpp", &mac_sites)] {
            let out =
                kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", file]);
            assert!(
                out.status.success(),
                "{compat} {file}\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            for site in sites {
                let lines = section(&dump, site);
                let [line] = lines.as_slice() else { panic!("{compat} {file} {site}\n{dump}") };
                assert!(
                    line.starts_with("incomplete(uncovered(discarded-alias-arg))"),
                    "{compat} {file} {site}: {line}\n{dump}"
                );
            }
        }
    }
}

#[test]
fn opaque_alias_and_staged_heads_refuse_without_row_exemption() {
    let dir = scratch("selection-coverage-opaque-staged");
    let source = "template<bool> struct Sel {};\n\
                  template<class> constexpr bool T1 = false;\n\
                  template<class...> struct Box {};\n\
                  template<class A, class B> using First = A;\n\
                  template<class A, class B> using Fwd = First<A, B>;\n\
                  struct X { using a = int; };\n\
                  struct Y { template<class A, class B> using Mem = A; };\n\
                  template<bool> struct Cond { template<class I, class E> using type = I; };\n\
                  template<> struct Cond<false> { template<class I, class E> using type = E; };\n\
                  template<bool C, class I, class E> using CondT = typename Cond<C>::template type<I, E>;\n\
                  template<class... Ts> using Count = Sel<sizeof...(Ts) == 0>;\n\
                  template<template<class...> class TT, class... Ts> using Ap = TT<Ts...>;\n\
                  template<int N> using SzN = Sel<sizeof(N) == 0>;\n\
                  template<class T> void c1(T) noexcept(T1<CondT<true, int, typename T::a*>>) {}\n\
                  template<class T> void c2(T) noexcept(T1<Count<int, typename T::a*>>) {}\n\
                  template<class T> void c3(T) noexcept(T1<Ap<First, int, typename T::a*>>) {}\n\
                  template<class T> void c4(T) noexcept(T1<SzN<sizeof(typename T::a)>>) {}\n\
                  template<class T> void c5(T) noexcept(T1<Fwd<int, typename T::a*>>) {}\n\
                  template<bool B> struct K {\n\
                      template<class T, class = Sel<T1<CondT<B, int, typename T::a*>>>> void d(T) {}\n\
                  };\n\
                  template<template<class...> class TT> struct Z {\n\
                      template<class T, class = Sel<T1<TT<int, typename T::a>>>> void d(T) {}\n\
                  };\n\
                  template<class U> struct Q {\n\
                      template<class T, class = Sel<T1<typename U::template Mem<int, typename T::a>>>> void d(T) {}\n\
                  };\n\
                  void u() {\n\
                      c1(X{}); c2(X{}); c3(X{}); c4(X{}); c5(X{});\n\
                      K<false> kf; kf.d(X{});\n\
                      K<true> kt; kt.d(X{});\n\
                      Z<Box> zb; zb.d(X{});\n\
                      Z<First> zf; zf.d(X{});\n\
                      Q<Y> q; q.d(X{});\n\
                  }\n";
    let lam_source = "template<bool> struct Sel {};\n\
                      template<class> constexpr bool T1 = false;\n\
                      template<class A, class B> using First = A;\n\
                      struct X { using a = int; };\n\
                      template<template<class...> class TT> void lam() {\n\
                          auto l = [](auto x, Sel<T1<TT<int, typename decltype(x)::a>>>* = nullptr) {};\n\
                          l(X{});\n\
                      }\n\
                      void u() { lam<First>(); }\n";
    std::fs::write(dir.join("staged.cpp"), source).unwrap();
    std::fs::write(dir.join("staged_lam.cpp"), lam_source).unwrap();
    let sites: Vec<String> = positions(source, "::a")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("{line}:{}", col.parse::<usize>().unwrap() + 2)
        })
        .collect();
    assert_eq!(sites.len(), 8);
    let lam_sites: Vec<String> = positions(lam_source, "::a")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("{line}:{}", col.parse::<usize>().unwrap() + 2)
        })
        .collect();
    assert_eq!(lam_sites.len(), 1);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "staged.cpp"]);
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for site in &sites {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            assert!(
                line.starts_with("incomplete(uncovered(discarded-alias-arg))"),
                "{compat} {site}: {line}\n{dump}"
            );
        }
        let lam_out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .current_dir(&dir)
            .arg("-std=c++20")
            .args([compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "staged_lam.cpp"])
            .output()
            .unwrap();
        assert!(lam_out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&lam_out.stderr));
        let lam_dump = String::from_utf8(lam_out.stdout).unwrap();
        for site in &lam_sites {
            let lines = section(&lam_dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} lam {site}\n{lam_dump}") };
            assert!(
                line.starts_with("incomplete(uncovered(discarded-alias-arg))"),
                "{compat} lam {site}: {line}\n{lam_dump}"
            );
        }
    }
}

#[test]
fn spliced_patterns_and_clear_controls() {
    let dir = scratch("selection-coverage-spliced-and-clear");
    let source = "template<bool> struct Sel {};\n\
                  template<class> constexpr bool T1 = false;\n\
                  template<class...> struct Box {};\n\
                  template<class A, class B> using First = A;\n\
                  struct X { using a = int; };\n\
                  struct Y { template<class V> using MA = typename V::a; };\n\
                  template<class T> using A2 = typename T::a;\n\
                  template<class T> using A5 = typename T::a;\n\
                  template<class U> using A8 = Box<A5<U>>;\n\
                  template<class T> using A9 = typename T::a;\n\
                  template<template<class> class TT, class T> using Ap1 = TT<T>;\n\
                  template<class T, class = typename T::a> struct D2 {};\n\
                  template<class T, typename T::a = 0> struct D3 {};\n\
                  template<class T> using AL = decltype([] { return typename T::a{}; });\n\
                  template<class U> void p1(U) noexcept(T1<First<int, A2<U>>>) {}\n\
                  template<class V> void p2(V) noexcept(T1<First<int, A8<V>>>) {}\n\
                  template<class V> void p3(V) noexcept(T1<First<int, Ap1<A9, V>>>) {}\n\
                  template<class U> struct QM {\n\
                      template<class T, class = Sel<T1<First<int, typename U::template MA<T>>>>> void d(T) {}\n\
                  };\n\
                  template<class U> void p4(U) noexcept(T1<First<int, D2<U>>>) {}\n\
                  template<class U> void p5(U) noexcept(T1<First<int, D3<U>>>) {}\n\
                  template<class T> Box<typename T::a> clear1(T) { return {}; }\n\
                  template<class T> void clear2(T) noexcept(T1<typename T::a*>) {}\n\
                  template<class T> Sel<sizeof(typename T::a) == 4> clear3(T) { return {}; }\n\
                  void u() {\n\
                      p1(X{}); p2(X{}); p3(X{}); QM<Y>{}.d(X{}); p4(X{}); p5(X{});\n\
                      AL<X> al; (void)al;\n\
                      (void)clear1(X{}); clear2(X{}); (void)clear3(X{});\n\
                  }\n";
    std::fs::write(dir.join("spliced.cpp"), source).unwrap();
    let clear_start = source.lines().position(|l| l.contains("clear1")).unwrap() + 1;
    let sites: Vec<(usize, String)> = positions(source, "::a")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            let line_num = line.parse::<usize>().unwrap();
            (line_num, format!("{line_num}:{}", col.parse::<usize>().unwrap() + 2))
        })
        .collect();
    assert_eq!(sites.len(), 10);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "spliced.cpp"]);
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for (line_num, site) in &sites {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            if *line_num >= clear_start {
                assert!(
                    line.starts_with("complete ") && !line.ends_with(" rows=0"),
                    "{compat} clear {site}: {line}\n{dump}"
                );
            } else {
                assert!(
                    line.starts_with("incomplete(uncovered(spliced-pattern))"),
                    "{compat} spliced {site}: {line}\n{dump}"
                );
            }
        }
    }
}

#[test]
fn arg_lists_carry_through_pch_and_module_image() {
    let dir = scratch("selection-coverage-arg-list-carry");
    let hdr = "template<class A, class B> using First = A;\n\
               template<class> constexpr bool T1 = false;\n\
               struct X { using a = int; };\n\
               constexpr bool operator==(X, X) { return true; }\n\
               template<class T> void hp(T) noexcept(T1<First<int, void(typename T::a)>>) {}\n";
    let pch_use = "void run() { hp(X{}); }\n";
    let mod_src = "export module opaque_mod;\n\
                   export struct X {\n\
                       template<int N> static constexpr int f() { return N; }\n\
                       static constexpr int v = 1;\n\
                   };\n\
                   export template<class T> int hm(T) { return T::template f<T::v>(); }\n";
    let mod_use = "import opaque_mod;\nint run() { return hm(X{}); }\n";
    std::fs::write(dir.join("h.hpp"), hdr).unwrap();
    std::fs::write(dir.join("pch_use.cpp"), pch_use).unwrap();
    std::fs::write(dir.join("opaque_mod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("mod_use.cpp"), mod_use).unwrap();

    let hdr_site = {
        let pos = &positions(hdr, "T::a")[0];
        let (l, c) = pos.split_once(':').unwrap();
        format!("h.hpp:{l}:{}", c.parse::<usize>().unwrap() + 3)
    };
    let mod_site = {
        let pos = &positions(mod_src, "T::v")[0];
        let (l, c) = pos.split_once(':').unwrap();
        format!("opaque_mod.cppm:{l}:{}", c.parse::<usize>().unwrap() + 3)
    };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let made_pch = kiln(
            &dir,
            &[compat, "-fkiln-written-ref-keys", "-x", "c++-header", "h.hpp", "-o", "h.pch"],
        );
        assert!(made_pch.status.success(), "{}", String::from_utf8_lossy(&made_pch.stderr));
        let used_pch = kiln(
            &dir,
            &[
                compat,
                "-fsyntax-only",
                "-fkiln-dump-selection-coverage",
                "-include-pch",
                "h.pch",
                "pch_use.cpp",
            ],
        );
        assert!(used_pch.status.success(), "{}", String::from_utf8_lossy(&used_pch.stderr));
        let pch_dump = String::from_utf8(used_pch.stdout).unwrap();
        let pch_lines = section(&pch_dump, &hdr_site);
        let [pch_line] = pch_lines.as_slice() else { panic!("{compat} {hdr_site}\n{pch_dump}") };
        assert!(
            pch_line.starts_with("incomplete(uncovered(discarded-alias-arg))"),
            "{compat} pch {hdr_site}: {pch_line}\n{pch_dump}"
        );

        let made_mod = kiln(
            &dir,
            &[
                compat,
                "-fkiln-written-ref-keys",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "opaque_mod.cppm",
                "-o",
                "opaque_mod.pcm",
            ],
        );
        assert!(made_mod.status.success(), "{}", String::from_utf8_lossy(&made_mod.stderr));
        let used_mod = kiln(
            &dir,
            &[
                compat,
                "-v",
                "-fsyntax-only",
                "-fkiln-dump-selection-coverage",
                "-fkiln-bmi-image",
                "-fmodule-file=opaque_mod=opaque_mod.pcm",
                "mod_use.cpp",
            ],
        );
        let diag = String::from_utf8(used_mod.stderr).unwrap();
        assert!(used_mod.status.success(), "{compat}\n{diag}");
        assert!(
            diag.contains("imported 'opaque_mod' from its declaration image"),
            "{compat}\n{diag}"
        );
        let mod_dump = String::from_utf8(used_mod.stdout).unwrap();
        let mod_lines = section(&mod_dump, &mod_site);
        let [mod_line] = mod_lines.as_slice() else { panic!("{compat} {mod_site}\n{mod_dump}") };
        assert!(
            mod_line.starts_with("incomplete(uncovered(discarded-alias-arg))"),
            "{compat} bmi {mod_site}: {mod_line}\n{mod_dump}"
        );
    }
}

#[test]
fn complete_twin_group_rows_carry_complete_ordinary_and_adl_routes() {
    use kiln_ast::written_refs::{
        REF_DEPENDENT, RefRole, RouteKind, RouteState, SelectionCoverage,
    };
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("selection-coverage-twin-routes");
    let source = "namespace ops {\n\
                  struct X {};\n\
                  constexpr bool operator==(X, X) { return true; }\n\
                  }\n\
                  namespace caller {\n\
                  using namespace ops;\n\
                  template<class T> bool check(T) requires (T{} == T{});\n\
                  template<class T> bool check(T) requires (T{} == T{}) { return true; }\n\
                  bool ok = check(ops::X{});\n\
                  }\n";
    let path = dir.join("twin_routes.cpp");
    std::fs::write(&path, source).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let args =
            ["-std=c++20", "-fsyntax-only", compat, path.to_str().unwrap()].map(str::to_owned);
        let mut options = FrontEndOptions::default();
        options.written_refs = true;
        options.written_ref_keys = true;
        let out = run_front_end("kiln++", &args, options, |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let ix = refs.selection_coverage_index(ast, fe.sm);
            let op_sites: Vec<_> = refs
                .iter()
                .filter_map(|(id, row)| {
                    (row.flags & REF_DEPENDENT != 0 && row.role == RefRole::Operator).then_some(id)
                })
                .collect();
            assert_eq!(op_sites.len(), 2, "{compat}: expected both requires-clause == sites");

            for &site in &op_sites {
                assert_eq!(
                    refs.selection_coverage(ast, &ix, site),
                    SelectionCoverage::Complete,
                    "{compat}: twin site must be Complete"
                );
                let group = refs.selection_group(ast, &ix, site).expect("closed twin group");
                assert_eq!(group.twins.len(), 1, "{compat}: expected one twin");

                let mut row_count = 0usize;
                let mut saw_ordinary_udir = false;
                let mut saw_adl = false;
                for member in std::iter::once(site).chain(group.twins.iter().copied()) {
                    for (_, r) in refs.specs_of(member) {
                        row_count += 1;
                        assert_eq!(
                            refs.spec_route_state(r),
                            RouteState::Complete,
                            "{compat}: spec row must have RouteState::Complete"
                        );
                        assert!(refs.spec_routes_complete(r), "{compat}: ROUTES_COMPLETE unset");
                        for route in refs.spec_routes(r) {
                            match route.kind {
                                RouteKind::Ordinary { udir: Some(_), .. } => {
                                    saw_ordinary_udir = true;
                                }
                                RouteKind::AdlNamespace { .. } => saw_adl = true,
                                _ => {}
                            }
                        }
                    }
                    for (_, r) in refs.subst_rows_of(member) {
                        row_count += 1;
                        assert_eq!(
                            refs.subst_route_state(r),
                            RouteState::Complete,
                            "{compat}: subst row must have RouteState::Complete"
                        );
                        assert!(refs.subst_routes_complete(r), "{compat}: ROUTES_COMPLETE unset");
                        for route in refs.subst_routes(r) {
                            match route.kind {
                                RouteKind::Ordinary { udir: Some(_), .. } => {
                                    saw_ordinary_udir = true;
                                }
                                RouteKind::AdlNamespace { .. } => saw_adl = true,
                                _ => {}
                            }
                        }
                    }
                }
                assert!(row_count >= 1, "{compat}: expected recorded rows on twin group");
                assert!(
                    saw_ordinary_udir,
                    "{compat}: expected Ordinary route with using-directive path"
                );
                assert!(saw_adl, "{compat}: expected AdlNamespace route");
            }
        })
        .unwrap();
        assert!(out.value.is_some(), "{out:?}");
    }
}

#[test]
fn verify_selection_twins_with_decl_extents_active() {
    let dir = scratch("selection-coverage-verify-decl-extents");
    let source = "struct Box {\n\
                  using Elem = long long;\n\
                  static constexpr bool ready() { return true; }\n\
                  };\n\
                  template<class T> requires (sizeof(typename T::Elem) >= 4 && T::ready())\n\
                  void check_constraint(T);\n\
                  template<class T> requires (sizeof(typename T::Elem) >= 4 && T::ready())\n\
                  void check_constraint(T) {}\n\
                  template<class T> void check_noexcept(T)\n\
                      noexcept(sizeof(typename T::Elem) >= 4 && T::ready());\n\
                  template<class T> void check_noexcept(T)\n\
                      noexcept(sizeof(typename T::Elem) >= 4 && T::ready()) {}\n\
                  void use() {\n\
                      check_constraint(Box{});\n\
                      check_noexcept(Box{});\n\
                  }\n";
    let file = dir.join("twins_extents.cpp");
    std::fs::write(&file, source).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[
                "-fsyntax-only",
                compat,
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-selection-coverage",
                "twins_extents.cpp",
            ],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "{compat}: verify with -fkiln-decl-extents failed:\n{stderr}"
        );
        assert!(stderr.is_empty(), "{compat}: unexpected diagnostics:\n{stderr}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        for name in ["Elem", "ready"] {
            let locs = positions(source, name);
            assert!(locs.len() >= 4, "{compat}: expected paired {name} sites");
            for pos in &locs[locs.len() - 4..] {
                let rows = section(&stdout, pos);
                assert!(
                    rows.iter().any(|r| r.starts_with("complete ")),
                    "{compat}: {name} at {pos} should be complete:\n{stdout}"
                );
            }
        }
    }
}

#[test]
fn out_of_line_ctor_param_twins_verify_cleanly() {
    let dir = scratch("selection-coverage-out-of-line-ctor");
    let source = "template<class T> struct Z {\n\
                  Z(typename T::t);\n\
                  };\n\
                  struct P { using t = int; };\n\
                  template<class T> Z<T>::Z(typename T::t) {}\n\
                  void use() { Z<P> z(1); (void)z; }\n";
    let file = dir.join("ctor.cpp");
    std::fs::write(&file, source).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[
                "-fsyntax-only",
                compat,
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-selection-coverage",
                "ctor.cpp",
            ],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{compat}: ctor verify failed:\n{stderr}");
        assert!(stderr.is_empty(), "{compat}: unexpected diagnostics:\n{stderr}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        for pos in ["2:15", "5:39"] {
            let rows = section(&stdout, pos);
            assert!(
                rows.iter().any(|r| r.starts_with("complete part=ParamType[0] twins=")),
                "{compat}: {pos} should be a complete ParamType twin:\n{stdout}"
            );
        }
    }
}

#[test]
fn out_of_line_partial_spec_member_args_verify_cleanly() {
    let dir = scratch("selection-coverage-partial-member-args");
    let source = "template<class T> struct X { using type = void; };\n\
                  template<class T, class E = void> struct F;\n\
                  template<class T> struct F<T, typename X<T>::type> {\n\
                    int g() const;\n\
                    template<class C> int f(C) const;\n\
                  };\n\
                  template<class T> int F<T, typename X<T>::type>::g() const { return 1; }\n\
                  template<class T> template<class C>\n\
                  int F<T, typename X<T>::type>::f(C c) const { return c; }\n\
                  int use() { return F<int>().g() + F<long>().f(2); }\n";
    let file = dir.join("partial_member.cpp");
    std::fs::write(&file, source).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[
                "-fsyntax-only",
                compat,
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-selection-coverage",
                "partial_member.cpp",
            ],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{compat}: partial member verify failed:\n{stderr}");
        assert!(stderr.is_empty(), "{compat}: unexpected diagnostics:\n{stderr}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        for pos in ["3:46", "7:43", "9:25"] {
            let rows = section(&stdout, pos);
            assert!(
                rows.iter().any(|r| r.starts_with("complete part=Args[0] twins=")),
                "{compat}: {pos} should be a complete Args twin:\n{stdout}"
            );
        }
    }
}

#[test]
fn redeclared_attributes_and_non_template_friends_partition_cleanly() {
    let dir = scratch("selection-coverage-redecl-attrs-friends");
    let source = "struct alignas(32) Wide { char c; };\n\
                  template<class T> struct C {\n\
                    using Type = Wide;\n\
                    static constexpr int Boundary = 32;\n\
                    static int size, type, expr;\n\
                  };\n\
                  template<class T> alignas(sizeof(typename C<T>::Type)) int C<T>::size;\n\
                  template<class T> alignas(typename C<T>::Type) int C<T>::type;\n\
                  template<class T> alignas(C<T>::Boundary) int C<T>::expr;\n\
                  struct W {\n\
                    template<class T> int m(T t) __attribute__((enable_if(t < 0, \"neg\")));\n\
                  };\n\
                  template<class T> int W::m(T t) __attribute__((enable_if(t < 0, \"neg\"))) {\n\
                    return 7;\n\
                  }\n\
                  class B;\n\
                  template<class T> struct A { struct Member { static int get(const B &b); }; };\n\
                  class B {\n\
                    template<class T> friend class A<T>::Member;\n\
                    int n = 1;\n\
                  };\n\
                  int use() {\n\
                    W w;\n\
                    return C<int>::size + C<int>::type + C<int>::expr + w.m(-1);\n\
                  }\n";
    let file = dir.join("attrs_friends.cpp");
    std::fs::write(&file, source).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[
                "-fsyntax-only",
                compat,
                "-Wno-unsupported-friend",
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-selection-coverage",
                "attrs_friends.cpp",
            ],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{compat}: attrs/friends verify failed:\n{stderr}");
        assert!(stderr.is_empty(), "{compat}: unexpected diagnostics:\n{stderr}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        for pos in ["7:49", "8:42", "9:33", "11:57", "13:60"] {
            let rows = section(&stdout, pos);
            assert!(
                rows.iter().any(|r| r.contains("incomplete(uncovered(decl-attribute))")),
                "{compat}: {pos} should report uncovered(decl-attribute):\n{stdout}"
            );
        }
        let friend_rows = section(&stdout, "19:38");
        assert!(
            friend_rows.iter().any(|r| r.contains("incomplete(uncovered(friend-template-decl))")),
            "{compat}: 19:38 should report uncovered(friend-template-decl):\n{stdout}"
        );
        assert!(
            !friend_rows.iter().any(|r| r.starts_with("complete")),
            "{compat}: 19:38 must never report complete:\n{stdout}"
        );
    }
}

#[test]
fn member_friend_declarations_report_uncovered() {
    let dir = scratch("selection-coverage-member-friends");
    for (tag, fwd) in [("redecl", "class S;\n"), ("single", "")] {
        let fn_src = format!(
            "struct X {{ using a = int; }};\n\
             template <class T> struct O {{ static int f(typename T::a); }};\n\
             {fwd}\
             class S {{\n\
               template <class T> friend int O<T>::f(typename T::a);\n\
               static const int x = 1;\n\
             }};\n\
             template <class T> int O<T>::f(typename T::a) {{ return S::x; }}\n\
             int u() {{ return O<X>::f(0); }}\n"
        );
        let fn_name = format!("fn_{tag}.cpp");
        std::fs::write(dir.join(&fn_name), &fn_src).unwrap();
        let friend_line = if fwd.is_empty() { 4 } else { 5 };

        let cls_src = format!(
            "{fwd}\
             template <class T> struct O {{\n\
               struct In {{ static int get(); }};\n\
             }};\n\
             class S {{\n\
               template <class T> friend struct O<T>::In;\n\
               static const int x = 1;\n\
             }};\n\
             template <class T> int O<T>::In::get() {{ return S::x; }}\n\
             int u() {{ return O<int>::In::get(); }}\n"
        );
        let cls_name = format!("cls_{tag}.cpp");
        std::fs::write(dir.join(&cls_name), &cls_src).unwrap();
        let cls_friend_line = if fwd.is_empty() { 5 } else { 6 };

        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for (file, line, min_entries) in
                [(&fn_name, friend_line, 2usize), (&cls_name, cls_friend_line, 1usize)]
            {
                let out = kiln(
                    &dir,
                    &[
                        "-fsyntax-only",
                        compat,
                        "-Wno-unsupported-friend",
                        "-fkiln-written-ref-keys",
                        "-fkiln-decl-extents",
                        "-fkiln-dump-selection-coverage",
                        file,
                    ],
                );
                let stderr = String::from_utf8_lossy(&out.stderr);
                assert!(out.status.success(), "{file} {compat}: verify failed:\n{stderr}");
                assert!(stderr.is_empty(), "{file} {compat}: unexpected diagnostics:\n{stderr}");
                let stdout = String::from_utf8_lossy(&out.stdout);
                let prefix = format!("coverage  {line}:");
                let rows: Vec<&str> = stdout.lines().filter(|l| l.starts_with(&prefix)).collect();
                assert!(
                    rows.len() >= min_entries,
                    "{file} {compat}: expected >= {min_entries} dependent entries on line {line}:\n{stdout}"
                );
                for row in rows {
                    assert!(
                        row.contains("incomplete(uncovered(friend-template-decl))"),
                        "{file} {compat}: friend entry must report uncovered(friend-template-decl): {row}"
                    );
                    assert!(
                        !row.contains("  complete"),
                        "{file} {compat}: friend entry must never report complete: {row}"
                    );
                }
            }
        }
    }
}

#[test]
fn member_class_template_friends_report_uncovered() {
    let dir = scratch("selection-coverage-member-tmpl-friends");
    let tmpl_src = "template <class T> concept C = true;\n\
                    template <class T, class U> concept Same = true;\n\
                    class S;\n\
                    template <class T> struct O {\n\
                      template <class U> struct In { static int get(const S &s); };\n\
                      template <C U> struct CIn { static int get(const S &s); };\n\
                      template <class U> requires C<U> struct RIn { static int get(const S &s); };\n\
                      template <T N> struct DY { static int get(const S &s); };\n\
                      template <Same<T> U> struct ConD { static int get(const S &s); };\n\
                      template <class U> requires Same<T, U> struct ReqD { static int get(const S &s); };\n\
                      template <template <class> class F> struct Z { static int get(const S &s); };\n\
                      template <class... U> struct P { static int get(const S &s); };\n\
                      struct Mid { template <class U> struct In { static int get(const S &s); }; };\n\
                    };\n\
                    template <class T> struct O<T *> {\n\
                      template <int N> struct In { static int get(const S &s); };\n\
                    };\n\
                    class S {\n\
                      template <class T> template <class V> friend struct O<T>::In;\n\
                      template <class T> template <C V> friend struct O<T>::CIn;\n\
                      template <class T> template <class V> requires C<V> friend struct O<T>::RIn;\n\
                      template <class T> template <T N> friend struct O<T>::DY;\n\
                      template <class T> template <Same<T> V> friend struct O<T>::ConD;\n\
                      template <class T> template <class V> requires Same<T, V> friend struct O<T>::ReqD;\n\
                      template <class T> template <template <class> class G> friend struct O<T>::Z;\n\
                      template <class T> template <class... V> friend struct O<T>::P;\n\
                      template <class T> template <int M> friend struct O<T *>::In;\n\
                      template <class T> template <class V> friend struct O<T>::Mid::In;\n\
                      int x = 1;\n\
                    };\n\
                    template <class T> template <class U> int O<T>::In<U>::get(const S &s) { return s.x; }\n\
                    int u() { S s; return O<int>::In<int>::get(s); }\n";
    std::fs::write(dir.join("member_tmpl_friends.cpp"), tmpl_src).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[
                "-fsyntax-only",
                compat,
                "-Wno-unsupported-friend",
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-selection-coverage",
                "member_tmpl_friends.cpp",
            ],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "member_tmpl_friends {compat}: verify failed:\n{stderr}");
        assert!(stderr.is_empty(), "member_tmpl_friends {compat}: unexpected diags:\n{stderr}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut checked = 0usize;
        for line in 19..=28 {
            let prefix = format!("coverage  {line}:");
            for row in stdout.lines().filter(|l| l.starts_with(&prefix)) {
                checked += 1;
                assert!(
                    row.contains("incomplete(uncovered(friend-template-decl))"),
                    "member_tmpl_friends {compat} line {line}: must be uncovered(friend-template-decl): {row}"
                );
                assert!(
                    !row.contains("  complete"),
                    "member_tmpl_friends {compat} line {line}: must never be complete: {row}"
                );
            }
        }
        assert!(
            checked >= 10,
            "member_tmpl_friends {compat}: expected >= 10 friend entries:\n{stdout}"
        );
    }
}

const REQUIRES_UNCOVERED_SRC: &str = "namespace probe {
struct Good { using Tag = int; };
struct Bad {};
constexpr int hit(Good) { return 1; }
constexpr int hit(int) { return 1; }
template<bool B> struct BoolBox {};

// Uncovered: requires-expressions outside Constraint parts.
template<class T> bool fn_body_if(T t) {
  if constexpr (requires { hit(t); }) { return true; }
  return false;
}
template<class T> constexpr bool fn_body_ret(T t) {
  return requires(T u) { hit(u); };
}
template<class T> struct StaticInit {
  static constexpr bool in_cls = requires(T t) { hit(t); };
  static const bool out_cls;
};
template<class T> const bool StaticInit<T>::out_cls = requires(T t) { hit(t); };
inline constexpr auto gen_lam = [](auto t) {
  return requires { hit(t); };
};
template<class T> bool fn_gen_lam(T t) {
  auto l = [](auto u) { return requires { hit(u); }; };
  return l(t);
}
template<class T> constexpr bool var_tmpl = requires(T t) { hit(t); };
template<class T> struct Nsdmi {
  bool b = requires(T t) { hit(t); };
};
template<class T> bool def_arg(T, bool b = requires(T t) { hit(t); }) { return b; }
template<class T> struct StaticAssertBox {
  static_assert(requires(T t) { hit(t); } || true);
};
template<class T> auto ret_type(T t) -> BoolBox<requires { hit(t); }>;
template<class T> auto ret_type(T t) -> BoolBox<requires { hit(t); }> { return {}; }
template<class T> void noexc_spec(T t) noexcept(requires { hit(t); }) {}
template<class T> struct ExplBox {
  explicit(requires(T t) { hit(t); }) ExplBox(T) {}
};
template<class T> struct BaseBox : BoolBox<requires(T t) { hit(t); }> {};
template<class T, bool B> struct PartialBox { static constexpr int v = 0; };
template<class T> struct PartialBox<T, requires(T t) { hit(t); }> {
  static constexpr int v = 1;
};
template<class T> bool nested_body(T t) {
  return requires { requires requires { hit(t); }; };
}
template<class T> concept LamInConcept = [] { return requires(T t) { hit(t); }; }();
#define REQ_WRAP(T, expr) requires(T t) { expr; }
template<class T> bool macro_body(T) { return REQ_WRAP(T, hit(t)); }

// Spliced requires-expressions (also uncovered, never complete).
template<class T> using AliasReq = BoolBox<requires(T t) { hit(t); }>;
template<class T, bool B = requires(T t) { hit(t); }> struct DefTargReq {};

// Positive controls: Constraint parts and normal non-requires sites.
template<class T> concept OnlyBadHit = requires(T t) { hit(t); };
template<class T> concept HasHit = requires(T t) { hit(t); };
template<class T> concept NestedHasHit = requires(T t) { requires requires { hit(t); }; };
template<class T> bool constrained_fn(T t) requires requires(T u) { hit(u); };
template<class T> bool constrained_fn(T t) requires requires(T u) { hit(u); } { return true; }
bool constrained_fn(...) { return false; }
template<class T> bool req_param_fn(T) requires requires(typename T::Tag p) { hit(p); } { return true; }
template<class T> bool req_param_fn(...) { return false; }
template<class T> int normal_body(T t) { return hit(t); }
template<class T> struct NormalStatic { static constexpr int v = hit(T{}); };
inline constexpr auto normal_lam = [](auto t) { return hit(t); };

void run() {
  (void)fn_body_if(Bad{});
  (void)fn_body_ret(Bad{});
  (void)fn_body_ret(Good{});
  (void)StaticInit<Bad>::in_cls;
  (void)StaticInit<Good>::in_cls;
  bool out_bad = StaticInit<Bad>::out_cls;
  bool out_good = StaticInit<Good>::out_cls;
  (void)out_bad; (void)out_good;
  (void)gen_lam(Bad{});
  (void)gen_lam(Good{});
  (void)fn_gen_lam(Bad{});
  (void)fn_gen_lam(Good{});
  (void)var_tmpl<Bad>;
  (void)var_tmpl<Good>;
  Nsdmi<Bad> nb; (void)nb;
  Nsdmi<Good> ng; (void)ng;
  (void)def_arg(Bad{});
  (void)def_arg(Good{});
  StaticAssertBox<Bad> sab; (void)sab;
  StaticAssertBox<Good> sag; (void)sag;
  (void)ret_type(Bad{});
  (void)ret_type(Good{});
  static_assert(!noexcept(noexc_spec(Bad{})));
  static_assert(noexcept(noexc_spec(Good{})));
  ExplBox<Bad> eb(Bad{}); (void)eb;
  ExplBox<Good> eg(Good{}); (void)eg;
  BaseBox<Bad> bb; (void)bb;
  BaseBox<Good> bg; (void)bg;
  static_assert(PartialBox<Bad, false>::v == 1);
  static_assert(PartialBox<Good, true>::v == 1);
  (void)nested_body(Bad{});
  (void)nested_body(Good{});
  static_assert(!LamInConcept<Bad>);
  static_assert(LamInConcept<Good>);
  (void)macro_body(Bad{});
  (void)macro_body(Good{});
  AliasReq<Bad> arb; (void)arb;
  DefTargReq<Bad> drb; (void)drb;
  static_assert(!OnlyBadHit<Bad>);
  static_assert(!HasHit<Bad>);
  static_assert(HasHit<Good>);
  static_assert(!NestedHasHit<Bad>);
  static_assert(NestedHasHit<Good>);
  (void)constrained_fn(Bad{});
  (void)constrained_fn(Good{});
  (void)req_param_fn<Good>(Good{});
  (void)normal_body(Good{});
  (void)NormalStatic<Good>::v;
  (void)normal_lam(Good{});
}
}
";

fn check_requires_holder_api(compat: &str, path: &Path, source: &str) {
    use kiln_ast::written_refs::{CoverageGap, REF_DEPENDENT, SelectionCoverage, Uncovered};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let args = ["-std=c++20", "-fsyntax-only", compat, path.to_str().unwrap()].map(str::to_owned);
    let mut options = FrontEndOptions::default();
    options.written_refs = true;
    options.written_ref_keys = true;
    let fe_out = run_front_end("kiln++", &args, options, |fe| {
        let ast = fe.ast;
        let refs = &ast.written_refs;
        let ix = refs.selection_coverage_index(ast, fe.sm);
        let find_dep = |off: usize| {
            refs.iter()
                .find(|(_, row)| {
                    row.flags & REF_DEPENDENT != 0
                        && fe.sm.offset_of(row.range.lo).is_some_and(|(_, o)| o as usize == off)
                })
                .expect("dependent site")
        };

        let body_off = source.find("if constexpr (requires { hit(t); })").unwrap()
            + "if constexpr (requires { ".len();
        let (body_site, body_entry) = find_dep(body_off);
        let req_gap =
            SelectionCoverage::Incomplete(CoverageGap::Uncovered { kind: Uncovered::RequiresExpr });
        assert_eq!(refs.selection_coverage(ast, &ix, body_site), req_gap);
        assert_eq!(refs.holder_coverage(ast, &ix, body_entry.enclosing.unwrap()), req_gap);

        let concept_off = source.find("concept OnlyBadHit = requires(T t) { hit(t); }").unwrap()
            + "concept OnlyBadHit = requires(T t) { ".len();
        let (concept_site, concept_entry) = find_dep(concept_off);
        assert_eq!(refs.selection_coverage(ast, &ix, concept_site), SelectionCoverage::Complete);
        assert_eq!(
            refs.holder_coverage(ast, &ix, concept_entry.enclosing.unwrap()),
            SelectionCoverage::Complete
        );
    })
    .unwrap();
    assert!(fe_out.value.is_some(), "{fe_out:?}");
}

#[test]
fn requires_expr_outside_constraint_reports_uncovered() {
    let dir = scratch("selection-coverage-requires-expr");
    let source = REQUIRES_UNCOVERED_SRC;
    let path = dir.join("requires_uncovered.cpp");
    std::fs::write(&path, source).unwrap();

    let spliced_line = source.lines().position(|l| l.contains("AliasReq")).unwrap() + 1;
    let positive_line = source.lines().position(|l| l.contains("OnlyBadHit")).unwrap() + 1;
    let run_line = source.lines().position(|l| l.contains("void run()")).unwrap() + 1;

    let hit_sites: Vec<(usize, String)> = positions(source, "hit(")
        .into_iter()
        .filter_map(|pos| {
            let line_num = pos.split_once(':').unwrap().0.parse::<usize>().unwrap();
            (line_num > 5 && line_num < run_line).then_some((line_num, pos))
        })
        .collect();
    let req_param_tag = {
        let tag_pos = positions(source, "T::Tag");
        let (l, c) = tag_pos[0].split_once(':').unwrap();
        format!("{l}:{}", c.parse::<usize>().unwrap() + 3)
    };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "requires_uncovered.cpp"],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{compat}\n{stderr}");
        assert!(stderr.is_empty(), "{compat}: unexpected diagnostics:\n{stderr}");
        let dump = String::from_utf8(out.stdout).unwrap();

        let (mut uncovered, mut spliced, mut positive) = (0usize, 0usize, 0usize);
        for (line_num, site) in &hit_sites {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            if *line_num < spliced_line {
                uncovered += 1;
                assert!(
                    line.starts_with("incomplete(uncovered(requires-expr))"),
                    "{compat} uncovered {site}: {line}\n{dump}"
                );
            } else if *line_num < positive_line {
                spliced += 1;
                assert!(
                    line.starts_with("incomplete(uncovered(spliced-pattern))"),
                    "{compat} spliced {site}: {line}\n{dump}"
                );
            } else {
                positive += 1;
                assert!(
                    line.starts_with("complete ") && !line.ends_with(" rows=0"),
                    "{compat} positive {site}: {line}\n{dump}"
                );
            }
        }
        assert_eq!((uncovered, spliced, positive), (19, 2, 9), "{compat}");

        let tag_lines = section(&dump, &req_param_tag);
        let [tag_line] = tag_lines.as_slice() else { panic!("{compat} {req_param_tag}\n{dump}") };
        assert!(
            tag_line.starts_with("complete part=Constraint[0]") && !tag_line.ends_with(" rows=0"),
            "{compat} req param {req_param_tag}: {tag_line}\n{dump}"
        );
        check_requires_holder_api(compat, &path, source);
    }
}

fn assert_single_coverage_line(dump: &str, site: &str, expected_prefix: &str, nonzero_rows: bool) {
    let lines = section(dump, site);
    let [line] = lines.as_slice() else { panic!("{site}\n{dump}") };
    assert!(line.starts_with(expected_prefix), "{site}: {line}\n{dump}");
    if nonzero_rows {
        assert!(!line.ends_with(" rows=0"), "{site}: {line}\n{dump}");
    }
}

fn check_requires_pch_carry(dir: &Path, compat: &str, hdr_body: &str, hdr_concept: &str) {
    let made = kiln(
        dir,
        &[compat, "-fkiln-written-ref-keys", "-x", "c++-header", "req_h.hpp", "-o", "req_h.pch"],
    );
    assert!(made.status.success(), "{compat}\n{}", String::from_utf8_lossy(&made.stderr));
    let used = kiln(
        dir,
        &[
            compat,
            "-fsyntax-only",
            "-fkiln-dump-selection-coverage",
            "-include-pch",
            "req_h.pch",
            "pch_use.cpp",
        ],
    );
    assert!(used.status.success(), "{compat}\n{}", String::from_utf8_lossy(&used.stderr));
    let dump = String::from_utf8(used.stdout).unwrap();
    assert_single_coverage_line(&dump, hdr_body, "incomplete(uncovered(requires-expr))", false);
    assert_single_coverage_line(&dump, hdr_concept, "complete part=Constraint[0]", true);
}

fn check_requires_module_image_carry(dir: &Path, compat: &str, mod_hits: &[String]) {
    let made = kiln(
        dir,
        &[
            compat,
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "req_cov_mod.cppm",
            "-o",
            "req_cov_mod.pcm",
        ],
    );
    assert!(made.status.success(), "{compat}\n{}", String::from_utf8_lossy(&made.stderr));
    let used = kiln(
        dir,
        &[
            compat,
            "-v",
            "-fsyntax-only",
            "-fkiln-dump-selection-coverage",
            "-fkiln-bmi-image",
            "-fmodule-file=req_cov_mod=req_cov_mod.pcm",
            "mod_use.cpp",
        ],
    );
    let diag = String::from_utf8(used.stderr).unwrap();
    assert!(used.status.success(), "{compat}\n{diag}");
    assert!(diag.contains("imported 'req_cov_mod' from its declaration image"), "{compat}\n{diag}");
    let dump = String::from_utf8(used.stdout).unwrap();
    assert_single_coverage_line(&dump, &mod_hits[0], "incomplete(uncovered(requires-expr))", false);
    assert_single_coverage_line(&dump, &mod_hits[1], "incomplete(uncovered(requires-expr))", false);
    assert_single_coverage_line(&dump, &mod_hits[2], "complete part=Constraint[0]", true);
}

#[test]
fn requires_expr_uncovered_carries_through_pch_and_module_image() {
    let dir = scratch("selection-coverage-requires-carry");
    let hdr = "struct Good {};\n\
               struct Bad {};\n\
               constexpr int hit(Good) { return 1; }\n\
               template<class T> bool body_req(T t) { return requires { hit(t); }; }\n\
               template<class T> concept ConceptReq = requires(T t) { hit(t); };\n";
    let pch_use = "void run() { (void)body_req(Bad{}); static_assert(!ConceptReq<Bad>); }\n";
    let mod_src = "export module req_cov_mod;\n\
                   export struct Good {};\n\
                   export struct Bad {};\n\
                   export constexpr int hit(Good) { return 1; }\n\
                   export template<class T> bool body_req(T t) { return requires { hit(t); }; }\n\
                   export template<class T> struct StaticReq {\n\
                     static constexpr bool v = requires { hit(T{}); };\n\
                   };\n\
                   export template<class T> concept ConceptReq = requires { hit(T{}); };\n";
    let mod_use = "import req_cov_mod;\n\
                   void run() {\n\
                     (void)body_req(Bad{}); (void)StaticReq<Bad>::v;\n\
                     static_assert(!ConceptReq<Bad>);\n\
                   }\n";
    std::fs::write(dir.join("req_h.hpp"), hdr).unwrap();
    std::fs::write(dir.join("pch_use.cpp"), pch_use).unwrap();
    std::fs::write(dir.join("req_cov_mod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("mod_use.cpp"), mod_use).unwrap();

    let hdr_hits = positions(hdr, "hit(t)");
    let hdr_body = format!("req_h.hpp:{}", hdr_hits[0]);
    let hdr_concept = format!("req_h.hpp:{}", hdr_hits[1]);
    let mod_hits: Vec<String> = positions(mod_src, "hit(")
        .into_iter()
        .skip(1)
        .map(|p| format!("req_cov_mod.cppm:{p}"))
        .collect();
    assert_eq!((hdr_hits.len(), mod_hits.len()), (2, 3));

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        check_requires_pch_carry(&dir, compat, &hdr_body, &hdr_concept);
        check_requires_module_image_carry(&dir, compat, &mod_hits);
    }
}

#[test]
fn requires_expr_hidden_friend_and_member_constraints_stay_complete() {
    let dir = scratch("selection-coverage-requires-friend-member");
    let source = "namespace fm {
struct Good {};
struct Bad {};
constexpr int hit(Good) { return 1; }

template<class T> struct HiddenFriendBadOnly {
  friend constexpr int hf_bad(HiddenFriendBadOnly, int) requires requires { hit(T{}); } { return 1; }
  friend constexpr int hf_bad(HiddenFriendBadOnly, long) { return 2; }
};
template<class T> struct HiddenFriendBoth {
  friend constexpr int hf_both(HiddenFriendBoth, int) requires requires { hit(T{}); } { return 1; }
  friend constexpr int hf_both(HiddenFriendBoth, long) { return 2; }
};
template<class T> struct HiddenFriendParam {
  friend constexpr int hf_param(HiddenFriendParam, int) requires requires(T t) { hit(t); } { return 1; }
  friend constexpr int hf_param(HiddenFriendParam, long) { return 2; }
};
template<class T> struct HiddenFriendBody {
  friend constexpr bool hf_body(HiddenFriendBody) { return requires { hit(T{}); }; }
};
template<class T> struct MemberReqBadOnly {
  constexpr int m(int) requires requires { hit(T{}); } { return 1; }
  constexpr int m(long) { return 2; }
};
template<class T> struct MemberReqBoth {
  constexpr int m(int) requires requires { hit(T{}); } { return 1; }
  constexpr int m(long) { return 2; }
};

void run() {
  static_assert(hf_bad(HiddenFriendBadOnly<Bad>{}, 0) == 2);
  static_assert(hf_both(HiddenFriendBoth<Bad>{}, 0) == 2);
  static_assert(hf_both(HiddenFriendBoth<Good>{}, 0) == 1);
  static_assert(hf_param(HiddenFriendParam<Bad>{}, 0) == 2);
  static_assert(hf_param(HiddenFriendParam<Good>{}, 0) == 1);
  static_assert(!hf_body(HiddenFriendBody<Bad>{}));
  static_assert(MemberReqBadOnly<Bad>{}.m(0) == 2);
  static_assert(MemberReqBoth<Bad>{}.m(0) == 2);
  static_assert(MemberReqBoth<Good>{}.m(0) == 1);
}
}
";
    std::fs::write(dir.join("friend_member.cpp"), source).unwrap();
    let hits: Vec<String> = positions(source, "hit(").into_iter().skip(1).collect();
    assert_eq!(hits.len(), 6);

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "friend_member.cpp"],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{compat}\n{stderr}");
        assert!(stderr.is_empty(), "{compat}: unexpected diagnostics:\n{stderr}");
        let dump = String::from_utf8(out.stdout).unwrap();

        for idx in [0, 1, 2, 4, 5] {
            assert_single_coverage_line(&dump, &hits[idx], "complete part=Constraint[0]", true);
        }
        assert_single_coverage_line(&dump, &hits[3], "incomplete(uncovered(requires-expr))", false);
    }
}

#[test]
fn qualified_friends_in_class_templates_report_uncovered() {
    let dir = scratch("selection-coverage-qualified-friends");
    let non_tmpl_src = "struct X { using a = int; };\n\
                        template <class T> struct Elem { static int f(int); static int f(double); };\n\
                        template <class T> class Box {\n\
                          friend int Elem<T>::f(int);\n\
                          static int s;\n\
                        public:\n\
                          typename T::a normal_member(typename T::a x) { return x; }\n\
                        };\n\
                        template <class T> int Box<T>::s = 7;\n\
                        template <class T> int Elem<T>::f(int) { return Box<T>::s; }\n\
                        int u() { Box<X> b; return Elem<X>::f(0) + b.normal_member(1); }\n";
    let tmpl_member_src = "template <class T> class Wrap;\n\
                           template <class T> struct Host {\n\
                             template <class U> static int g(U, Wrap<T> &);\n\
                           };\n\
                           template <class T> class Wrap {\n\
                             template <class U> friend int Host<T>::g(U, Wrap<T> &);\n\
                             int secret = 3;\n\
                           };\n\
                           template <class T> template <class U> int Host<T>::g(U, Wrap<T> &w) { return w.secret; }\n\
                           int u() { Wrap<int> w; return Host<int>::g(0, w); }\n";
    let overload_src = "template <class T> struct PartnerA {\n\
                          static int f(int);\n\
                          static int f(double);\n\
                        };\n\
                        template <class T> class TargetA {\n\
                          friend int PartnerA<T>::f(int);\n\
                          static int s;\n\
                        };\n\
                        template <class T> int TargetA<T>::s = 1;\n\
                        template <class T> int PartnerA<T>::f(int) { return TargetA<T>::s; }\n\
                        template <class T> struct PartnerB {\n\
                          static int f(int);\n\
                          static int f(long);\n\
                        };\n\
                        template <class T> class TargetB { friend int PartnerB<T>::f(long); static int s; };\n\
                        template <class T> int TargetB<T>::s = 2;\n\
                        template <class T> int PartnerB<T>::f(long) { return TargetB<T>::s; }\n\
                        int u() { return PartnerA<int>::f(1) + PartnerB<int>::f(1L); }\n";
    std::fs::write(dir.join("non_tmpl.cpp"), non_tmpl_src).unwrap();
    std::fs::write(dir.join("tmpl_member.cpp"), tmpl_member_src).unwrap();
    std::fs::write(dir.join("overload.cpp"), overload_src).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (file, friend_lines, complete_lines) in [
            ("non_tmpl.cpp", &[4usize][..], &[7usize][..]),
            ("tmpl_member.cpp", &[6usize][..], &[][..]),
            ("overload.cpp", &[6usize, 15usize][..], &[][..]),
        ] {
            let out = kiln(
                &dir,
                &[
                    "-fsyntax-only",
                    compat,
                    "-fkiln-written-ref-keys",
                    "-fkiln-decl-extents",
                    "-fkiln-dump-selection-coverage",
                    file,
                ],
            );
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{file} {compat}: verify failed:\n{stderr}");
            assert!(stderr.is_empty(), "{file} {compat}: unexpected diags:\n{stderr}");
            let stdout = String::from_utf8_lossy(&out.stdout);
            for &line in friend_lines {
                let prefix = format!("coverage  {line}:");
                let rows: Vec<_> = stdout.lines().filter(|l| l.starts_with(&prefix)).collect();
                assert!(
                    !rows.is_empty(),
                    "{file} {compat}: missing friend entries on line {line}:\n{stdout}"
                );
                for row in rows {
                    assert!(
                        row.contains("incomplete(uncovered(friend-template-decl))"),
                        "{file} {compat} line {line}: must be uncovered(friend-template-decl): {row}"
                    );
                    assert!(
                        !row.contains("  complete"),
                        "{file} {compat} line {line}: must never be complete: {row}"
                    );
                }
            }
            for &line in complete_lines {
                let prefix = format!("coverage  {line}:");
                let rows: Vec<_> = stdout.lines().filter(|l| l.starts_with(&prefix)).collect();
                assert!(
                    !rows.is_empty(),
                    "{file} {compat}: missing control entries on line {line}:\n{stdout}"
                );
                for row in rows {
                    assert!(
                        row.contains("  complete"),
                        "{file} {compat} line {line}: ordinary member must remain complete: {row}"
                    );
                }
            }
        }
    }
}

#[test]
fn substitution_evidence_refuses_unsubstituted_friend_parts() {
    let dir = scratch("selection-coverage-evidence-friends");
    let prelude = "struct X { using type = int; constexpr X() {} };\n\
                   struct Y { using type = long; constexpr Y() {} };\n\
                   constexpr int chk(X) { return 1; } constexpr long chk(long) { return 1; }\n";
    let cases = [
        (
            "friend_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> struct A {{ friend void hc(T t) pre(chk(t)); }};\n\
                 void hc(X t) pre(chk(t)) {{}}\n\
                 A<X> ax;\n"
            ),
            vec!["4:54"],
            "incomplete(uncovered(friend-template-decl))",
        ),
        (
            "friend_nested_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> struct O {{ struct N {{ friend void hn(T t) pre(chk(t)); }}; }};\n\
                 void hn(X t) pre(chk(t)) {{}}\n\
                 O<X>::N n;\n"
            ),
            vec!["4:65"],
            "incomplete(uncovered(friend-template-decl))",
        ),
        (
            "friend_spec_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> void gc(T t) pre(chk(t)) {{}}\n\
                 template<class T> struct A {{ friend void gc<T>(T t) pre(chk(t)); }};\n\
                 A<X> ax; void use() {{ gc(X{{}}); }}\n"
            ),
            vec!["5:57"],
            "incomplete(uncovered(friend-template-decl))",
        ),
        (
            "dep_friend_class_tmpl.cpp",
            "-std=c++23",
            concat!(
                "struct H { template<class U> struct Xn; };\n",
                "template<class T> struct S { template<class U> friend class T::Xn; };\n",
                "S<H> s;\n",
            )
            .to_owned(),
            vec!["2:64"],
            "incomplete(uncovered(friend-template-decl))",
        ),
        (
            "friend_spec_sub_entries.cpp",
            "-std=c++23",
            format!(
                "{prelude}template<class T> void g(T t) {{}}\n\
                 template<class T> struct A {{ friend void g<>(typename T::type); friend void g<>(typename T::type*); }};\n\
                 A<X> ax;\n"
            ),
            vec!["5:58", "5:93"],
            "incomplete(uncovered(friend-template-decl))",
        ),
    ];
    for (file, std, src, positions_to_check, expected) in cases {
        std::fs::write(dir.join(file), &src).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let out = kiln(
                &dir,
                &[
                    "-fsyntax-only",
                    std,
                    compat,
                    "-Wno-unsupported-friend",
                    "-fkiln-written-ref-keys",
                    "-fkiln-decl-extents",
                    "-fkiln-dump-selection-coverage",
                    file,
                ],
            );
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{file} {compat}: verify failed:\n{stderr}");
            let stdout = String::from_utf8_lossy(&out.stdout);
            for pos in &positions_to_check {
                let rows = section(&stdout, pos);
                assert!(!rows.is_empty(), "{file} {compat}: missing entry at {pos}:\n{stdout}");
                for row in rows {
                    assert!(
                        row.starts_with(expected),
                        "{file} {compat} {pos}: expected {expected}: {row}"
                    );
                }
            }
        }
    }
}

#[test]
fn substitution_evidence_refuses_unsubstituted_non_friend_parts() {
    let dir = scratch("selection-coverage-evidence-non-friends");
    let prelude = "struct X { using type = int; constexpr X() {} };\n\
                   constexpr int chk(X) { return 1; }\n";
    let cases = [
        (
            "block_fn_noexcept.cpp",
            "-std=c++23",
            format!(
                "{prelude}template<class T> int fn(T t) {{ void bf3(T) noexcept(noexcept(chk(T{{}}))); return 0; }}\n\
                 int u = fn(X{{}});\n"
            ),
            vec!["3:63"],
        ),
        (
            "block_fn_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> int fn(T t) {{ void bf4(T u) pre(chk(u)); return 0; }}\n\
                 int u = fn(X{{}});\n"
            ),
            vec!["3:51"],
        ),
        (
            "lambda_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> int fn(T t) {{ auto l = [](T u) pre(chk(u)) {{ return 0; }}; return l(t); }}\n\
                 int u = fn(X{{}});\n"
            ),
            vec!["3:54"],
        ),
        (
            "declared_only_fn_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> void ft(T u) pre(chk(u));\n\
                 void use() {{ ft(X{{}}); }}\n"
            ),
            vec!["3:36"],
        ),
        (
            "declared_only_member_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> struct A {{ void mc(T u) pre(chk(u)); }};\n\
                 A<X> ax; void use() {{ ax.mc(X{{}}); }}\n"
            ),
            vec!["3:47"],
        ),
    ];
    for (file, std, src, positions_to_check) in cases {
        std::fs::write(dir.join(file), &src).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let out = kiln(
                &dir,
                &[
                    "-fsyntax-only",
                    std,
                    compat,
                    "-fkiln-written-ref-keys",
                    "-fkiln-decl-extents",
                    "-fkiln-dump-selection-coverage",
                    file,
                ],
            );
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{file} {compat}: verify failed:\n{stderr}");
            let stdout = String::from_utf8_lossy(&out.stdout);
            for pos in &positions_to_check {
                let rows = section(&stdout, pos);
                assert!(!rows.is_empty(), "{file} {compat}: missing entry at {pos}:\n{stdout}");
                for row in rows {
                    assert!(
                        row.starts_with("incomplete(uncovered(unsubstituted-part))"),
                        "{file} {compat} {pos}: expected uncovered(unsubstituted-part): {row}"
                    );
                }
            }
        }
    }
}

#[test]
fn substitution_evidence_keeps_sound_and_multi_inst_cases_accurate() {
    let dir = scratch("selection-coverage-evidence-sound");
    let sound_src = concat!(
        "struct X { using t1 = int; using t2 = long; using t3 = short; using t4 = char; static constexpr bool ok = true; };\n",
        "struct Y { using t1 = int; using t2 = long; using t3 = short; using t4 = char; static constexpr bool ok = false; };\n",
        "template<class U> struct B {};\n",
        "void h_ne(X) noexcept(true);\n",
        "void h_ne(Y) noexcept(false);\n",
        "template<class T> struct A {\n",
        "  friend void d1(typename T::t1);\n",
        "  typename T::t2 friend d3(A);\n",
        "  friend auto d_trail(T) -> typename T::t3;\n",
        "  friend B<typename T::t4>;\n",
        "  friend void h_ne(T) noexcept(T::ok);\n",
        "  friend int h_def(A, int x = T::ok ? 1 : 0) noexcept(T::ok) { return x; }\n",
        "};\n",
        "A<X> ax; A<Y> ay;\n",
    );
    let partial_ne_src = concat!(
        "struct X { static constexpr bool ok = true; };\n",
        "struct Y { static constexpr bool ok = false; };\n",
        "void h_one(X) noexcept(true);\n",
        "template<class T> struct A { friend void h_one(T) noexcept(T::ok); };\n",
        "A<X> ax; A<Y> ay;\n",
    );
    std::fs::write(dir.join("sound.cpp"), sound_src).unwrap();
    std::fs::write(dir.join("partial_ne.cpp"), partial_ne_src).unwrap();
    let sound_sites = ["7:30", "8:15", "9:41", "10:24", "11:35", "12:34", "12:58"];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[
                "-fsyntax-only",
                "-std=c++23",
                compat,
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-selection-coverage",
                "sound.cpp",
            ],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "sound {compat}: verify failed:\n{stderr}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        for pos in sound_sites {
            let rows = section(&stdout, pos);
            assert!(!rows.is_empty(), "sound {compat}: missing entry at {pos}:\n{stdout}");
            for row in rows {
                assert!(
                    row.starts_with("complete"),
                    "sound {compat} {pos}: must stay complete: {row}"
                );
            }
        }
        // Two instantiations where only A<X>'s friend noexcept was compared
        // (rows=1 for A<X>, 0 for A<Y>) must fail closed!
        let out2 = kiln(
            &dir,
            &[
                "-fsyntax-only",
                "-std=c++23",
                compat,
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-selection-coverage",
                "partial_ne.cpp",
            ],
        );
        let stderr2 = String::from_utf8_lossy(&out2.stderr);
        assert!(out2.status.success(), "partial_ne {compat}: verify failed:\n{stderr2}");
        let stdout2 = String::from_utf8_lossy(&out2.stdout);
        let rows = section(&stdout2, "4:63");
        assert!(!rows.is_empty(), "partial_ne {compat}: missing 4:63:\n{stdout2}");
        for row in rows {
            assert!(
                row.starts_with("incomplete(uncovered(friend-template-decl))"),
                "partial_ne {compat} 4:63: missing second instantiation must refuse: {row}"
            );
        }
    }
}

#[test]
fn requires_expr_query_time_distinguishes_adjacent_and_macro_sites() {
    let dir = scratch("selection-coverage-requires-query-time");
    let source = "namespace qt {
struct Good { using Tag = int; };
struct Bad {};
constexpr int hit(Good) { return 1; }

template<class T> typename T::Tag same_type_fn() {
  if constexpr (requires { typename T::Tag; }) { return 1; }
  return 0;
}
#define BOTH_CALL(t) (hit(t) || requires { hit(t); })
template<class T> bool both_call_fn(T t) { return BOTH_CALL(t); }
#define BOTH_TY_ARG(X) (sizeof(X) > 0 && requires { X; })
template<class T> bool both_ty_arg_fn() { return BOTH_TY_ARG(typename T::Tag); }
template<class T> constexpr int default_arg_fn(int = hit(T{})) { return 1; }
template<class T> constexpr bool call_default_req() {
  return requires { default_arg_fn<T>(); };
}

void run() {
  (void)same_type_fn<Good>();
  (void)both_call_fn(Good{});
  (void)both_ty_arg_fn<Good>();
  static_assert(default_arg_fn<Good>() == 1);
  static_assert(call_default_req<Good>());
}
}
";
    std::fs::write(dir.join("query_time.cpp"), source).unwrap();
    let tag_pos: Vec<String> = positions(source, "T::Tag")
        .into_iter()
        .map(|p| {
            let (l, c) = p.split_once(':').unwrap();
            format!("{l}:{}", c.parse::<usize>().unwrap() + 3)
        })
        .collect();
    assert_eq!(tag_pos.len(), 3);
    let macro_hits: Vec<String> = positions(source, "hit(t)");
    assert_eq!(macro_hits.len(), 2);
    let def_hit_pos = positions(source, "hit(T{})")[0].clone();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "query_time.cpp"],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{compat}\n{stderr}");
        assert!(stderr.is_empty(), "{compat}: unexpected diagnostics:\n{stderr}");
        let dump = String::from_utf8(out.stdout).unwrap();

        assert_single_coverage_line(&dump, &tag_pos[0], "complete part=ReturnType[0]", true);
        assert_single_coverage_line(
            &dump,
            &tag_pos[1],
            "incomplete(uncovered(requires-expr))",
            false,
        );
        assert_single_coverage_line(&dump, &macro_hits[0], "complete part=Body[0]", true);
        assert_single_coverage_line(
            &dump,
            &macro_hits[1],
            "incomplete(uncovered(requires-expr))",
            false,
        );
        assert_single_coverage_line(&dump, &def_hit_pos, "complete part=FunctionDefault[0]", true);

        let lines = section(&dump, &tag_pos[2]);
        assert_eq!(lines.len(), 2, "{compat} {}\n{dump}", tag_pos[2]);
        assert!(
            lines[0].starts_with("complete ") && !lines[0].ends_with(" rows=0"),
            "{compat} {} outside: {}\n{dump}",
            tag_pos[2],
            lines[0]
        );
        assert!(
            lines[1].starts_with("incomplete(uncovered(requires-expr))"),
            "{compat} {} inside: {}\n{dump}",
            tag_pos[2],
            lines[1]
        );
    }
}

#[test]
fn explicit_instantiation_decls_stay_in_evidence_set() {
    let dir = scratch("selection-coverage-explicit-inst-evidence");
    let mut cases: Vec<(String, &[&str], String, &str, &str)> = Vec::new();
    for (tag, prefix) in [("extern", "extern "), ("def", "")] {
        cases.push((
            format!("{tag}_friend_contract.cpp"),
            &["-std=c++26", "-Wno-unsupported-friend"],
            format!(
                "struct X {{ int v; }};\n\
                 bool chk(X); bool chk(long);\n\
                 template<class T> struct A {{\n\
                   friend void h(T t) pre(chk(t));\n\
                 }};\n\
                 void h(X t) pre(chk(t)) {{}}\n\
                 {prefix}template struct A<X>;\n\
                 A<X> a;\n\
                 void u() {{ h(X{{1}}); }}\n"
            ),
            "4:24",
            "incomplete(uncovered(friend-template-decl))",
        ));
        cases.push((
            format!("{tag}_partial_friend_noexcept.cpp"),
            &["-std=c++23"],
            format!(
                "struct X {{ static constexpr bool ok = true; }};\n\
                 struct Y {{ static constexpr bool ok = false; }};\n\
                 void h_one(X) noexcept(true);\n\
                 template<class T> struct A {{ friend void h_one(T) noexcept(T::ok); }};\n\
                 {prefix}template struct A<Y>;\n\
                 A<X> ax; A<Y> ay;\n"
            ),
            "4:63",
            "incomplete(uncovered(friend-template-decl))",
        ));
    }
    cases.push((
        "extern_declared_only_fn_contract.cpp".into(),
        &["-std=c++26"],
        "struct X { constexpr X() {} };\n\
         constexpr int chk(X) { return 1; }\n\
         template<class T> void ft(T u) pre(chk(u));\n\
         extern template void ft<X>(X);\n\
         void use() { ft(X{}); }\n"
            .into(),
        "3:36",
        "incomplete(uncovered(unsubstituted-part))",
    ));
    for (file, extra, src, pos, expected) in cases {
        std::fs::write(dir.join(&file), &src).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let mut args = vec!["-fsyntax-only", compat];
            args.extend_from_slice(extra);
            args.extend_from_slice(&[
                "-fkiln-written-ref-keys",
                "-fkiln-decl-extents",
                "-fkiln-dump-selection-coverage",
                &file,
            ]);
            let out = kiln(&dir, &args);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{file} {compat}: verify failed:\n{stderr}");
            let stdout = String::from_utf8_lossy(&out.stdout);
            let rows = section(&stdout, pos);
            assert!(!rows.is_empty(), "{file} {compat}: missing entry at {pos}:\n{stdout}");
            for row in rows {
                assert!(
                    row.starts_with(expected),
                    "{file} {compat} {pos}: expected {expected}: {row}"
                );
            }
        }
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers local-class and namespace-scope friend variants across compat 19/22"
)]
fn local_class_friend_redeclarations_partition_and_cover_cleanly() {
    let dir = scratch("selection-coverage-local-friends");
    let member_positions = |source: &str, needle: &str, col_offset: usize| -> Vec<String> {
        source
            .lines()
            .enumerate()
            .flat_map(|(line, text)| {
                text.match_indices(needle)
                    .map(move |(col, _)| format!("{}:{}", line + 1, col + 1 + col_offset))
            })
            .collect()
    };

    // 1a. Exact WP-5262 repro: local class inside a function template befriending
    // a block-scope function declaration.
    let fn_tmpl_repro = concat!(
        "struct X { using type = int; constexpr X() {} };\n",
        "void lf2(int);\n",
        "template<class T> void fn(T t) {\n",
        "    void lf2(typename T::type);\n",
        "    struct L { friend void lf2(typename T::type); };\n",
        "    L l;\n",
        "}\n",
        "void use() { fn(X{}); }\n",
    );

    // 1b. Return-type twin, unsubstituted noexcept twin pair (must fail closed),
    // and nested local class befriending enclosing local class's member function.
    let fn_tmpl_extra = concat!(
        "struct X { using type = int; static constexpr bool ok = true; constexpr X() {} };\n",
        "template<class T> void fn(T t) {\n",
        "    typename T::type lf_ret(int);\n",
        "    struct L1 { friend typename T::type lf_ret(int); };\n",
        "    L1 l1;\n",
        "    void lf_ne(typename T::type) noexcept(T::ok);\n",
        "    struct L2 { friend void lf_ne(typename T::type) noexcept(T::ok); };\n",
        "    L2 l2;\n",
        "    struct Outer {\n",
        "        void mem(typename T::type);\n",
        "        struct Inner { friend void mem(typename T::type); };\n",
        "        Inner in;\n",
        "    };\n",
        "    Outer o;\n",
        "}\n",
        "void use() { fn(X{}); }\n",
    );

    // 2. Local class inside a generic lambda (abbreviated and template-head forms)
    // befriending a block-scope function (including unsubstituted noexcept) or a
    // qualified namespace-scope function.
    let generic_lambda = concat!(
        "struct X { using type = int; static constexpr bool ok = true; constexpr X() {} };\n",
        "void lf2(int);\n",
        "auto gl_auto = [](auto t) {\n",
        "    using T = decltype(t);\n",
        "    void lf_a(typename T::type);\n",
        "    struct L { friend void lf_a(typename T::type); };\n",
        "    L l;\n",
        "    void lf_ne(typename T::type) noexcept(T::ok);\n",
        "    struct L2 { friend void lf_ne(typename T::type) noexcept(T::ok); };\n",
        "    L2 l2;\n",
        "};\n",
        "auto gl_tmpl = []<class T>(T t) {\n",
        "    void lf_b(typename T::type);\n",
        "    struct L { friend void lf_b(typename T::type); };\n",
        "    L l;\n",
        "    struct Lns { friend void ::lf2(typename T::type); };\n",
        "    Lns lns;\n",
        "};\n",
        "void use() { gl_auto(X{}); gl_tmpl(X{}); }\n",
    );

    // 3. Local class inside a member function of a class template befriending a
    // block-scope function (including unsubstituted noexcept) or a qualified
    // namespace-scope function.
    let class_tmpl_member = concat!(
        "struct X { using type = int; static constexpr bool ok = true; constexpr X() {} };\n",
        "void lf2(int);\n",
        "template<class T> struct S {\n",
        "    void fn(T t) {\n",
        "        void lf_m(typename T::type);\n",
        "        struct L { friend void lf_m(typename T::type); };\n",
        "        L l;\n",
        "        void lf_ne(typename T::type) noexcept(T::ok);\n",
        "        struct L2 { friend void lf_ne(typename T::type) noexcept(T::ok); };\n",
        "        L2 l2;\n",
        "        struct Lns { friend void ::lf2(typename T::type); };\n",
        "        Lns lns;\n",
        "    }\n",
        "};\n",
        "void use() { S<X>{}.fn(X{}); }\n",
    );

    // 4. Local class friend redeclaring a namespace-scope function (qualified,
    // no block-scope decl), plus a non-local class template friend and a hidden
    // friend definition signature instantiated with the class.
    let namespace_friend = concat!(
        "struct X { using type = int; constexpr X() {} };\n",
        "void lf2(int);\n",
        "template<class T> void fn_ns(T t) {\n",
        "    struct L { friend void ::lf2(typename T::type); };\n",
        "    L l;\n",
        "}\n",
        "template<class T> struct C {\n",
        "    friend void lf2(typename T::type);\n",
        "    friend typename T::type h_def(C, typename T::type x) { return x; }\n",
        "};\n",
        "C<X> cx;\n",
        "void use() { fn_ns(X{}); }\n",
    );

    for (name, src) in [
        ("fn_tmpl_repro.cpp", fn_tmpl_repro),
        ("fn_tmpl_extra.cpp", fn_tmpl_extra),
        ("generic_lambda.cpp", generic_lambda),
        ("class_tmpl_member.cpp", class_tmpl_member),
        ("namespace_friend.cpp", namespace_friend),
    ] {
        std::fs::write(dir.join(name), src).unwrap();
    }

    let check_site = |file: &str, compat: &str, stdout: &str, pos: &str, expected_prefix: &str| {
        let rows = section(stdout, pos);
        assert!(!rows.is_empty(), "{file} {compat}: missing entry at {pos}:\n{stdout}");
        for row in rows {
            assert!(
                row.starts_with(expected_prefix),
                "{file} {compat} {pos}: expected prefix `{expected_prefix}`, got `{row}`\n{stdout}"
            );
        }
    };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |file: &str| -> String {
            let out = kiln(
                &dir,
                &[
                    "-std=c++26",
                    "-fsyntax-only",
                    compat,
                    "-fkiln-written-ref-keys",
                    "-fkiln-decl-extents",
                    "-fkiln-dump-selection-coverage",
                    file,
                ],
            );
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{file} {compat}: verify failed:\n{stderr}");
            assert!(stderr.is_empty(), "{file} {compat}: unexpected diags:\n{stderr}");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };

        // 1a: exact repro
        let stdout = run("fn_tmpl_repro.cpp");
        let sites = member_positions(fn_tmpl_repro, "T::type", 3);
        assert_eq!(sites.len(), 2);
        for pos in &sites {
            check_site(
                "fn_tmpl_repro.cpp",
                compat,
                &stdout,
                pos,
                "complete part=ParamType[0] twins=",
            );
        }

        // 1b: return-type twin, unsubstituted noexcept twin pair, nested local-class member friend
        let stdout = run("fn_tmpl_extra.cpp");
        let type_sites = member_positions(fn_tmpl_extra, "T::type", 3);
        let ok_sites = member_positions(fn_tmpl_extra, "T::ok", 3);
        assert_eq!(type_sites.len(), 6);
        assert_eq!(ok_sites.len(), 2);
        for pos in &type_sites[0..2] {
            check_site(
                "fn_tmpl_extra.cpp",
                compat,
                &stdout,
                pos,
                "complete part=ReturnType[0] twins=",
            );
        }
        for pos in &type_sites[2..6] {
            check_site(
                "fn_tmpl_extra.cpp",
                compat,
                &stdout,
                pos,
                "complete part=ParamType[0] twins=",
            );
        }
        check_site(
            "fn_tmpl_extra.cpp",
            compat,
            &stdout,
            &ok_sites[0],
            "incomplete(uncovered(unsubstituted-part))",
        );
        check_site(
            "fn_tmpl_extra.cpp",
            compat,
            &stdout,
            &ok_sites[1],
            "incomplete(uncovered(friend-template-decl))",
        );

        // 2: generic lambda (abbreviated and template-head)
        let stdout = run("generic_lambda.cpp");
        let type_sites = member_positions(generic_lambda, "T::type", 3);
        let ok_sites = member_positions(generic_lambda, "T::ok", 3);
        assert_eq!(type_sites.len(), 7);
        assert_eq!(ok_sites.len(), 2);
        for pos in &type_sites[0..6] {
            check_site(
                "generic_lambda.cpp",
                compat,
                &stdout,
                pos,
                "complete part=ParamType[0] twins=",
            );
        }
        check_site(
            "generic_lambda.cpp",
            compat,
            &stdout,
            &type_sites[6],
            "incomplete(uncovered(friend-template-decl))",
        );
        check_site(
            "generic_lambda.cpp",
            compat,
            &stdout,
            &ok_sites[0],
            "incomplete(uncovered(unsubstituted-part))",
        );
        check_site(
            "generic_lambda.cpp",
            compat,
            &stdout,
            &ok_sites[1],
            "incomplete(uncovered(friend-template-decl))",
        );

        // 3: member function of a class template
        let stdout = run("class_tmpl_member.cpp");
        let type_sites = member_positions(class_tmpl_member, "T::type", 3);
        let ok_sites = member_positions(class_tmpl_member, "T::ok", 3);
        assert_eq!(type_sites.len(), 5);
        assert_eq!(ok_sites.len(), 2);
        for pos in &type_sites[0..4] {
            check_site("class_tmpl_member.cpp", compat, &stdout, pos, "complete part=ParamType[0]");
        }
        check_site(
            "class_tmpl_member.cpp",
            compat,
            &stdout,
            &type_sites[4],
            "incomplete(uncovered(friend-template-decl))",
        );
        check_site(
            "class_tmpl_member.cpp",
            compat,
            &stdout,
            &ok_sites[0],
            "incomplete(uncovered(unsubstituted-part))",
        );
        check_site(
            "class_tmpl_member.cpp",
            compat,
            &stdout,
            &ok_sites[1],
            "incomplete(uncovered(friend-template-decl))",
        );

        // 4: namespace-scope friend variants
        let stdout = run("namespace_friend.cpp");
        let type_sites = member_positions(namespace_friend, "T::type", 3);
        assert_eq!(type_sites.len(), 4);
        check_site(
            "namespace_friend.cpp",
            compat,
            &stdout,
            &type_sites[0],
            "incomplete(uncovered(friend-template-decl))",
        );
        check_site(
            "namespace_friend.cpp",
            compat,
            &stdout,
            &type_sites[1],
            "complete part=ParamType[0]",
        );
        check_site(
            "namespace_friend.cpp",
            compat,
            &stdout,
            &type_sites[2],
            "complete part=ReturnType[0]",
        );
        check_site(
            "namespace_friend.cpp",
            compat,
            &stdout,
            &type_sites[3],
            "complete part=ParamType[1]",
        );
    }
}
