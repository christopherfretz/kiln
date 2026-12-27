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
fn folded_template_operands_refuse_while_replayed_operands_are_complete() {
    // [temp.inst], [temp.dep.constexpr], [expr.sizeof].
    let dir = scratch("selection-coverage-folded-operands");
    let source = "namespace std { class type_info { long storage[2]; }; }\n\
                  template<bool> struct Sel {};\n\
                  template<class> constexpr bool T1 = false;\n\
                  template<unsigned long> int answer();\n\
                  struct X { using folded = int; using selected = int; };\n\
                  struct H {\n\
                      template<unsigned long> static int stat();\n\
                      template<unsigned long> int member();\n\
                      template<class T> void g() {\n\
                          (void)stat<sizeof(sizeof(typename T::folded))>();\n\
                          (void)member<sizeof(sizeof(typename T::folded))>();\n\
                      }\n\
                  };\n\
                  template<class T, class... Pack> void f() {\n\
                      static_assert(!T1<Sel<sizeof(sizeof(typename T::folded)) == 0>>);\n\
                      static_assert(!T1<int[sizeof(sizeof(typename T::folded))]>);\n\
                      static_assert(!T1<Sel<__alignof__(sizeof(typename T::folded)) == 0>>);\n\
                      static_assert(!T1<Sel<noexcept(sizeof(sizeof(typename T::folded)))>>);\n\
                      static_assert(!T1<Sel<sizeof(typeid(sizeof(typename T::folded))) == 0>>);\n\
                      static_assert(!T1<Sel<sizeof(true ? 1u : sizeof(typename T::folded)) == 0>>);\n\
                      (void)answer<sizeof(sizeof(typename T::folded))>();\n\
                      int (H::*p)() = &H::member<sizeof(sizeof(typename T::folded))>; (void)p;\n\
                      static_assert(sizeof(sizeof(typename T::selected)) > 0);\n\
                      int arr[sizeof(sizeof(typename T::selected))]; (void)arr;\n\
                      static_assert(!T1<Sel<sizeof(typename T::selected) == 0>>);\n\
                      static_assert(!T1<decltype(sizeof(typename T::selected))>);\n\
                      (void)typeid(sizeof(typename T::selected));\n\
                      (void)(sizeof...(Pack) + sizeof(sizeof(typename T::selected)));\n\
                  }\n\
                  template<class T> void g() noexcept(sizeof(sizeof(typename T::selected)) > 0) {}\n\
                  void run() { f<X>(); g<X>(); H{}.g<X>(); }\n";
    std::fs::write(dir.join("folded.cpp"), source).unwrap();
    let sites = |name: &str| -> Vec<String> {
        positions(source, name)
            .into_iter()
            .map(|pos| {
                let (line, col) = pos.split_once(':').unwrap();
                format!("{line}:{}", col.parse::<usize>().unwrap() + 2)
            })
            .collect()
    };
    let folded = sites("::folded");
    let replayed = sites("::selected");
    assert_eq!(folded.len(), 10);
    assert_eq!(replayed.len(), 7);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "folded.cpp"]);
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for site in &folded {
            let lines = section(&dump, site);
            assert!(
                matches!(lines.as_slice(), [line] if line.starts_with("incomplete(uncovered(folded-operand))")),
                "{compat} {site}: {lines:?}\n{dump}"
            );
        }
        for site in &replayed {
            let lines = section(&dump, site);
            assert!(
                matches!(lines.as_slice(), [line] if line.starts_with("complete ") && !line.ends_with(" rows=0")),
                "{compat} {site}: {lines:?}\n{dump}"
            );
        }
    }
}

#[test]
fn folded_operand_coverage_survives_pch_restore() {
    // [cpp.include], [temp.inst].
    let dir = scratch("selection-coverage-folded-pch");
    let hdr = "template<class> constexpr bool T1 = false;\n\
               struct X { using a = int; };\n\
               template<class T> void f() {\n\
                   (void)T1<int[sizeof(sizeof(typename T::a))]>;\n\
               }\n";
    std::fs::write(dir.join("folded.hpp"), hdr).unwrap();
    std::fs::write(dir.join("use.cpp"), "void run() { f<X>(); }\n").unwrap();
    let pos = &positions(hdr, "T::a")[0];
    let (line, col) = pos.split_once(':').unwrap();
    let site = format!("folded.hpp:{line}:{}", col.parse::<usize>().unwrap() + 3);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let made = kiln(
            &dir,
            &[
                compat,
                "-fkiln-written-ref-keys",
                "-x",
                "c++-header",
                "folded.hpp",
                "-o",
                "folded.pch",
            ],
        );
        assert!(made.status.success(), "{compat}\n{}", String::from_utf8_lossy(&made.stderr));
        let used = kiln(
            &dir,
            &[
                compat,
                "-v",
                "-fsyntax-only",
                "-fkiln-dump-selection-coverage",
                "-include-pch",
                "folded.pch",
                "use.cpp",
            ],
        );
        let diag = String::from_utf8_lossy(&used.stderr);
        assert!(
            used.status.success() && diag.contains("snapshot matches; restoring it"),
            "{compat}\n{diag}"
        );
        let dump = String::from_utf8(used.stdout).unwrap();
        let lines = section(&dump, &site);
        assert!(
            matches!(lines.as_slice(), [line] if line.starts_with("incomplete(uncovered(folded-operand))")),
            "{compat} {site}: {lines:?}\n{dump}"
        );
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
fn substitution_evidence_checks_non_friend_parts() {
    let dir = scratch("selection-coverage-evidence-non-friends");
    let prelude = "struct X { using type = int; constexpr X() {} };\n\
                   constexpr int chk(X) { return 1; }\n";
    let missing_contract = "incomplete(uncovered(unsubstituted-part)) part=Contract[0] rows=0";
    let cases = [
        (
            "block_fn_noexcept.cpp",
            "-std=c++23",
            format!(
                "{prelude}template<class T> int fn(T t) {{ void bf3(T) noexcept(noexcept(chk(T{{}}))); return 0; }}\n\
                 int u = fn(X{{}});\n"
            ),
            "3:63",
            "incomplete(uncovered(unsubstituted-part)) part=Noexcept[0] rows=0",
        ),
        (
            "block_fn_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> int fn(T t) {{ void bf4(T u) pre(chk(u)); return 0; }}\n\
                 int u = fn(X{{}});\n"
            ),
            "3:51",
            missing_contract,
        ),
        // WP-5261 substitutes the non-generic lambda contract with the call operator.
        (
            "lambda_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> int fn(T t) {{ auto l = [](T u) pre(chk(u)) {{ return 0; }}; return l(t); }}\n\
                 int u = fn(X{{}});\n"
            ),
            "3:54",
            "complete part=Contract[0] rows=1",
        ),
        (
            "declared_only_fn_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> void ft(T u) pre(chk(u));\n\
                 void use() {{ ft(X{{}}); }}\n"
            ),
            "3:36",
            missing_contract,
        ),
        (
            "declared_only_member_contract.cpp",
            "-std=c++26",
            format!(
                "{prelude}template<class T> struct A {{ void mc(T u) pre(chk(u)); }};\n\
                 A<X> ax; void use() {{ ax.mc(X{{}}); }}\n"
            ),
            "3:47",
            missing_contract,
        ),
    ];
    for (file, std, src, pos, expected) in cases {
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
            assert_eq!(section(&stdout, pos), [expected], "{file} {compat} {pos}:\n{stdout}");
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

/// Resolves a written-reference entry `id` to its owning declaration using the
/// public `holders(id)` -> `prototype_param_owner` / `text_owner` route, then
/// lifts real function/template parameters, `Friend` wrappers, and template
/// patterns to the writing template (or lambda call operator for a nested
/// prototype inside a lambda).
fn resolved_owner_via_holders(
    ast: &kiln_ast::Ast,
    refs: &kiln_ast::written_refs::WrittenRefs,
    id: kiln_ast::written_refs::WrittenRefId,
) -> kiln_ast::DeclId {
    use kiln_ast::decl::{DeclKind, FriendTarget};

    let holders = refs.holders(id);
    assert_eq!(holders.len(), 1, "expected single holder for entry {id:?}, got {holders:?}");
    let mut cur = refs.text_owner(holders[0]);
    for _ in 0..16 {
        if let Some(owner) = refs.prototype_param_owner(cur) {
            cur = owner;
            continue;
        }
        match ast.decls.get(cur).kind() {
            DeclKind::ParmVar
            | DeclKind::RequiresExprBody
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm => {
                cur = ast.decls.get(cur).ctx().expect("parameter has declaring ctx");
            }
            DeclKind::Friend => match ast.decls.friend_target(cur) {
                FriendTarget::Decl(target) => cur = target,
                FriendTarget::Type { .. } => break,
            },
            _ => break,
        }
    }
    ast.described_template(cur).unwrap_or(cur)
}

fn decl_name_str(ast: &kiln_ast::Ast, d: kiln_ast::DeclId) -> String {
    let n = ast.decls.get(d);
    match n.name().as_ident() {
        Some(sym) => ast.symbols().as_str(sym).to_owned(),
        None => format!("{:?}", n.kind()),
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "tests single/reopened namespace and keys off/on across CLI and front-end API"
)]
fn nested_prototype_param_reopened_namespace_regression() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{
        CoverageGap, REF_DEPENDENT, RegionPart, SelectionCoverage, Uncovered,
    };
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("selection-coverage-nested-proto-repro");
    let body = "\
namespace std {
template <class It> struct iterator_traits { using value_type = int; };
template <class T> T &&declval() noexcept;
}
";
    let templates = "\
template <class IteratorTy>
void sort1(IteratorTy a, IteratorTy b,
           int (*Compare)(const typename std::iterator_traits<IteratorTy>::value_type *,
                          const typename std::iterator_traits<IteratorTy>::value_type *)) {}

template <typename IterTy,
          typename Pred = bool (*)(const decltype(*std::declval<IterTy>()) &)>
bool has_n(IterTy &&b, IterTy &&e, unsigned n, Pred &&p) { return true; }
";

    for (tag, reopen) in [("single", false), ("reopened", true)] {
        let ns_head = if reopen {
            "namespace lib { struct early {}; }\nnamespace lib {\n"
        } else {
            "namespace lib {\nstruct early {};\n"
        };
        let src = format!("{body}{ns_head}{templates}}}\n");
        let file = format!("repro_{tag}.cpp");
        let path = dir.join(&file);
        std::fs::write(&path, &src).unwrap();

        let vt_pos = positions(&src, "value_type *");
        assert_eq!(vt_pos.len(), 2, "{tag}: expected two value_type sites");
        let declval_pos = positions(&src, "declval<IterTy>");
        assert_eq!(declval_pos.len(), 1, "{tag}: expected declval site");
        let star_pos = positions(&src, "*std::declval");
        assert_eq!(star_pos.len(), 1, "{tag}: expected unary '*' site");

        for keys in [false, true] {
            // CLI dump-written-refs: exit 0 and `in=(anonymous)@` preserved.
            let mut cli_args = vec![
                "--target=aarch64-unknown-linux-gnu",
                "-std=c++17",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
            ];
            if keys {
                cli_args.push("-fkiln-written-ref-keys");
            }
            cli_args.push(&file);
            let out = kiln(&dir, &cli_args);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{tag} keys={keys}: dump-written-refs failed:\n{stderr}");
            assert!(stderr.is_empty(), "{tag} keys={keys}: unexpected diagnostics:\n{stderr}");
            let wdump = String::from_utf8(out.stdout).unwrap();
            for pos in vt_pos.iter().chain(&declval_pos).chain(&star_pos) {
                assert!(
                    wdump.lines().any(
                        |l| l.starts_with(&format!("{pos}-")) && l.contains(" in=(anonymous)@")
                    ),
                    "{tag} keys={keys}: missing prototype-param enclosing at {pos}\n{wdump}"
                );
            }

            if keys {
                let cov_out = kiln(
                    &dir,
                    &[
                        "--target=aarch64-unknown-linux-gnu",
                        "-std=c++17",
                        "-fsyntax-only",
                        "-fkiln-written-refs",
                        "-fkiln-written-ref-keys",
                        "-fkiln-dump-selection-coverage",
                        &file,
                    ],
                );
                let cov_err = String::from_utf8_lossy(&cov_out.stderr);
                assert!(
                    cov_out.status.success(),
                    "{tag}: dump-selection-coverage failed:\n{cov_err}"
                );
                let cov_dump = String::from_utf8(cov_out.stdout).unwrap();
                for pos in &vt_pos {
                    assert_eq!(
                        section(&cov_dump, pos),
                        vec!["complete part=ParamType[2] rows=0".to_owned()],
                        "{tag} at {pos}\n{cov_dump}"
                    );
                }
                for pos in declval_pos.iter().chain(&star_pos) {
                    assert_eq!(
                        section(&cov_dump, pos),
                        vec![
                            "incomplete(uncovered(spliced-pattern)) part=DefaultArg[1] rows=0"
                                .to_owned()
                        ],
                        "{tag} at {pos}\n{cov_dump}"
                    );
                }
            }

            // Front-end API checks: holders -> prototype_param_owner, parts, coverage, faults.
            let fe_args = [
                "--target=aarch64-unknown-linux-gnu",
                "-std=c++17",
                "-fsyntax-only",
                path.to_str().unwrap(),
            ]
            .map(str::to_owned);
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            let fe_out = run_front_end("kiln++", &fe_args, opts, |fe| {
                let ast = fe.ast;
                let refs = &ast.written_refs;
                let ix = refs.selection_coverage_index(ast, fe.sm);
                assert!(
                    refs.selection_partition_faults(ast, &ix).is_empty(),
                    "{tag} keys={keys}: unexpected partition faults"
                );
                let dep_entries: Vec<_> =
                    refs.iter().filter(|(_, r)| r.flags & REF_DEPENDENT != 0).collect();
                assert_eq!(dep_entries.len(), 4, "{tag} keys={keys}: expected 4 dependent sites");

                for (id, row) in dep_entries {
                    let enc = row.enclosing.expect("prototype param enclosing");
                    assert_eq!(ast.decls.get(enc).kind(), DeclKind::ParmVar);
                    assert!(
                        refs.prototype_param_owner(enc).is_some(),
                        "{tag} keys={keys}: missing prototype_param_owner for {enc:?}"
                    );
                    let owner = resolved_owner_via_holders(ast, refs, id);
                    assert_eq!(ast.decls.get(owner).kind(), DeclKind::FunctionTemplate);
                    let spelling = fe.sm.span_text(row.range).unwrap();
                    match spelling {
                        "value_type" => {
                            assert_eq!(decl_name_str(ast, owner), "sort1");
                            if keys {
                                let g = refs.selection_group(ast, &ix, id).expect("sort1 group");
                                let p = g.part.expect("sort1 part");
                                assert_eq!((p.span.part, p.span.index), (RegionPart::ParamType, 2));
                                assert_eq!(
                                    refs.selection_coverage(ast, &ix, id),
                                    SelectionCoverage::Complete
                                );
                                assert_eq!(
                                    refs.holder_coverage(ast, &ix, enc),
                                    SelectionCoverage::Complete
                                );
                            } else {
                                assert_eq!(
                                    refs.selection_coverage(ast, &ix, id),
                                    SelectionCoverage::Incomplete(CoverageGap::KeysOff)
                                );
                            }
                        }
                        "declval" | "*" => {
                            assert_eq!(decl_name_str(ast, owner), "has_n");
                            if keys {
                                let g = refs.selection_group(ast, &ix, id).expect("has_n group");
                                let p = g.part.expect("has_n part");
                                assert_eq!(
                                    (p.span.part, p.span.index),
                                    (RegionPart::DefaultArg, 1)
                                );
                                let spliced =
                                    SelectionCoverage::Incomplete(CoverageGap::Uncovered {
                                        kind: Uncovered::SplicedPattern,
                                    });
                                assert_eq!(refs.selection_coverage(ast, &ix, id), spliced);
                                assert_eq!(refs.holder_coverage(ast, &ix, enc), spliced);
                            } else {
                                assert_eq!(
                                    refs.selection_coverage(ast, &ix, id),
                                    SelectionCoverage::Incomplete(CoverageGap::KeysOff)
                                );
                            }
                        }
                        other => panic!("unexpected dependent site '{other}'"),
                    }
                }
            })
            .unwrap();
            assert!(fe_out.value.is_some(), "{tag} keys={keys}: front-end failed: {fe_out:?}");
        }
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "covers full family of nested prototype-param shapes")]
fn nested_prototype_param_full_family_owners_and_coverage() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{
        CoverageGap, REF_DEPENDENT, RefRole, RegionPart, SelectionCoverage, Uncovered,
    };
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("selection-coverage-nested-proto-family");
    let preamble = "\
namespace std {
template <class It> struct iterator_traits { using value_type = int; };
template <class T> T &&declval() noexcept;
}
";
    let body = "\
struct Host {};
template <class It> struct tr { using value_type = int; };

// (a) Function parameter shapes
template <class T>
void fn_ptr(int (*Compare)(const typename std::iterator_traits<T>::value_type *)) {}

template <class T>
void fn_ref(int (&Compare)(const typename std::iterator_traits<T>::value_type *)) {}

template <class T>
void fn_memptr(int (Host::*Pm)(const typename std::iterator_traits<T>::value_type *)) {}

template <class T>
void fn_adjusted(int Compare(const typename std::iterator_traits<T>::value_type *)) {}

template <class T>
void fn_two_level(int (*Outer)(int (*Inner)(const typename std::iterator_traits<T>::value_type *))) {}

template <class T>
void fn_named_inner(int (*Compare)(const typename std::iterator_traits<T>::value_type *arg)) {}

// (b) Default template argument shapes
template <class T, typename Pred = bool (*)(const decltype(*std::declval<T>()) &)>
bool def_fn_tmpl(T &&b, Pred &&p) { return true; }

template <class T, typename Pred = bool (*)(const decltype(*std::declval<T>()) &)>
struct DefClassTmpl {};

template <class T, typename Pred = bool (*)(const decltype(*std::declval<T>()) &)>
int def_var_tmpl = 0;

template <class T, typename Pred = bool (*)(const decltype(*std::declval<T>()) &)>
using DefAliasTmpl = Pred;

// (c) Nested declarator suffixes
template <class T>
void trailing_ret_param(auto (*f)(int) -> typename std::iterator_traits<T>::value_type) {}

template <class T, typename P = auto (*)(int) -> typename std::iterator_traits<T>::value_type>
void trailing_ret_targ() {}

template <class T>
void trailing_ret_nested(void (*outer)(auto (*inner)(int) -> typename std::iterator_traits<T>::value_type)) {}

template <class T>
void noexcept_param(void (*f)() noexcept(noexcept(*std::declval<T>()))) {}

template <class T, typename P = void (*)() noexcept(noexcept(*std::declval<T>()))>
void noexcept_targ() {}

template <class T>
void noexcept_nested(void (*outer)(void (*inner)() noexcept(noexcept(*std::declval<T>())))) {}

template <class T>
concept ReqConcept = requires (int (*cb)(const typename std::iterator_traits<T>::value_type *)) { cb; };

template <class T>
requires requires (int (*cb)(const typename std::iterator_traits<T>::value_type *)) { cb; }
void req_head(T) {}

template <class T>
void req_tail(T) requires requires (int (*cb)(const typename std::iterator_traits<T>::value_type *)) { cb; } {}

// (d) Contexts & real redeclarations
struct MemberHost;
struct MemberHost {
  template <class T>
  void member_fn(int (*Compare)(const typename std::iterator_traits<T>::value_type *));

  template <class T, typename Pred = bool (*)(const decltype(*std::declval<T>()) &)>
  void member_def_targ();
};

template <class T>
void MemberHost::member_fn(int (*Compare)(const typename std::iterator_traits<T>::value_type *)) {}

template <class T, typename Pred>
void MemberHost::member_def_targ() {}

template <class U>
struct RedeclClassTmpl;
template <class U>
struct RedeclClassTmpl {
  void mf(int (*cb)(const typename std::iterator_traits<U>::value_type *));
  template <class T>
  void mft(int (*cb)(const typename std::iterator_traits<T>::value_type *));
  static int (*static_cb)(const typename std::iterator_traits<U>::value_type *);
};
template <class U>
void RedeclClassTmpl<U>::mf(int (*cb)(const typename std::iterator_traits<U>::value_type *)) {}
template <class U>
template <class T>
void RedeclClassTmpl<U>::mft(int (*cb)(const typename std::iterator_traits<T>::value_type *)) {}
template <class U>
int (*RedeclClassTmpl<U>::static_cb)(const typename std::iterator_traits<U>::value_type *) = nullptr;

struct FriendHost;
struct FriendHost {
  template <class T>
  friend void friend_fn_def(int (*Compare)(const typename std::iterator_traits<T>::value_type *)) {}

  template <class T>
  friend void friend_fn_decl(int (*Compare)(const typename std::iterator_traits<T>::value_type *));
};

template <class T>
void friend_fn_decl(int (*Compare)(const typename std::iterator_traits<T>::value_type *)) {}

template <class T, typename Pred = bool (*)(const decltype(*std::declval<T>()) &)>
void redecl_tmpl(int (*Compare)(const typename std::iterator_traits<T>::value_type *), Pred p);

template <class T, typename Pred>
void redecl_tmpl(int (*Compare)(const typename std::iterator_traits<T>::value_type *), Pred p) {}

template <class T>
void owned_ns_qual(int (*Compare)(const typename lib::tr<T>::value_type *)) {}

template <class T>
void lam_param_def(int x = [](const typename std::iterator_traits<T>::value_type *) { return 0; }(nullptr)) {}

template <class T>
void lam_nested_fnptr_def(int x = [](int (*cb)(const typename std::iterator_traits<T>::value_type *)) { return 0; }(nullptr)) {}

template <class T>
void glam_def(int x = [](auto *p) { return typename std::iterator_traits<T>::value_type{}; }((int*)nullptr)) {}
";

    for (tag, reopen) in [("single", false), ("reopened", true)] {
        let ns_head = if reopen {
            "namespace lib { struct early {}; }\nnamespace lib {\n"
        } else {
            "namespace lib {\nstruct early {};\n"
        };
        let src = format!("{preamble}{ns_head}{body}}}\n");
        let file = format!("family_{tag}.cpp");
        let path = dir.join(&file);
        std::fs::write(&path, &src).unwrap();

        let line_of = |needle: &str| -> u32 {
            src.lines()
                .enumerate()
                .find(|(_, l)| l.contains(needle))
                .map_or_else(|| panic!("{tag}: missing line '{needle}'"), |(i, _)| i as u32 + 1)
        };

        for keys in [false, true] {
            let mut cli_args = vec![
                "--target=aarch64-unknown-linux-gnu",
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
            ];
            if keys {
                cli_args.push("-fkiln-written-ref-keys");
            }
            cli_args.push(&file);
            let out = kiln(&dir, &cli_args);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{tag} keys={keys}: dump-written-refs failed:\n{stderr}");
            assert!(stderr.is_empty(), "{tag} keys={keys}: unexpected diagnostics:\n{stderr}");

            let fe_args = [
                "--target=aarch64-unknown-linux-gnu",
                "-std=c++20",
                "-fsyntax-only",
                path.to_str().unwrap(),
            ]
            .map(str::to_owned);
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            let fe_out = run_front_end("kiln++", &fe_args, opts, |fe| {
                let ast = fe.ast;
                let refs = &ast.written_refs;
                let ix = refs.selection_coverage_index(ast, fe.sm);
                if keys {
                    assert!(
                        refs.selection_partition_faults(ast, &ix).is_empty(),
                        "{tag} keys={keys}: partition faults: {:?}",
                        refs.selection_partition_faults(ast, &ix)
                    );
                }

                let entries_on = |needle: &str, text: &str| {
                    let ln = line_of(needle);
                    let matched: Vec<_> = refs
                        .iter()
                        .filter(|(_, r)| {
                            fe.sm.line_col(r.range.lo).is_some_and(|lc| lc.line == ln)
                                && fe.sm.span_text(r.range) == Some(text)
                        })
                        .collect();
                    assert!(
                        !matched.is_empty(),
                        "{tag} keys={keys}: missing '{text}' on line '{needle}'"
                    );
                    matched
                };

                // (a) Function parameter shapes + (c) nested suffixes + (d) members/friends/redecl/owned-ns
                let expected_complete: &[(&str, &str, &str, RegionPart, usize)] = &[
                    ("void fn_ptr(", "value_type", "fn_ptr", RegionPart::ParamType, 0),
                    ("void fn_ref(", "value_type", "fn_ref", RegionPart::ParamType, 0),
                    ("void fn_memptr(", "value_type", "fn_memptr", RegionPart::ParamType, 0),
                    ("void fn_adjusted(", "value_type", "fn_adjusted", RegionPart::ParamType, 0),
                    ("void fn_two_level(", "value_type", "fn_two_level", RegionPart::ParamType, 0),
                    ("void fn_named_inner(", "value_type", "fn_named_inner", RegionPart::ParamType, 0),
                    ("void trailing_ret_param(", "value_type", "trailing_ret_param", RegionPart::ParamType, 0),
                    ("void trailing_ret_nested(", "value_type", "trailing_ret_nested", RegionPart::ParamType, 0),
                    ("void noexcept_param(", "declval", "noexcept_param", RegionPart::ParamType, 0),
                    ("void noexcept_param(", "*", "noexcept_param", RegionPart::ParamType, 0),
                    ("void noexcept_nested(", "declval", "noexcept_nested", RegionPart::ParamType, 0),
                    ("void noexcept_nested(", "*", "noexcept_nested", RegionPart::ParamType, 0),
                    ("concept ReqConcept =", "value_type", "ReqConcept", RegionPart::Constraint, 0),
                    ("requires requires (int (*cb)", "value_type", "req_head", RegionPart::Constraint, 0),
                    ("void req_tail(T)", "value_type", "req_tail", RegionPart::Constraint, 0),
                    ("void member_fn(", "value_type", "member_fn", RegionPart::ParamType, 1),
                    ("void MemberHost::member_fn(", "value_type", "member_fn", RegionPart::ParamType, 1),
                    ("void mf(int (*cb)", "value_type", "mf", RegionPart::ParamType, 1),
                    ("void RedeclClassTmpl<U>::mf(", "value_type", "mf", RegionPart::ParamType, 1),
                    ("void mft(int (*cb)", "value_type", "mft", RegionPart::ParamType, 1),
                    ("void RedeclClassTmpl<U>::mft(", "value_type", "mft", RegionPart::ParamType, 1),
                    ("static int (*static_cb)(", "value_type", "static_cb", RegionPart::DeclType, 1),
                    ("int (*RedeclClassTmpl<U>::static_cb)(", "value_type", "static_cb", RegionPart::DeclType, 1),
                    ("friend void friend_fn_def(", "value_type", "friend_fn_def", RegionPart::ParamType, 0),
                    ("friend void friend_fn_decl(", "value_type", "friend_fn_decl", RegionPart::ParamType, 1),
                    ("void friend_fn_decl(int (*Compare)", "value_type", "friend_fn_decl", RegionPart::ParamType, 1),
                    ("void redecl_tmpl(int (*Compare)(const typename std::iterator_traits<T>::value_type *), Pred p);", "value_type", "redecl_tmpl", RegionPart::ParamType, 1),
                    ("void redecl_tmpl(int (*Compare)(const typename std::iterator_traits<T>::value_type *), Pred p) {}", "value_type", "redecl_tmpl", RegionPart::ParamType, 1),
                    ("void owned_ns_qual(", "value_type", "owned_ns_qual", RegionPart::ParamType, 0),
                ];

                for &(needle, text, owner_name, expected_part, expected_twins) in expected_complete {
                    for (id, row) in entries_on(needle, text) {
                        assert_ne!(
                            row.flags & REF_DEPENDENT,
                            0,
                            "{tag} keys={keys}: expected dependent '{text}' on '{needle}'"
                        );
                        let owner = resolved_owner_via_holders(ast, refs, id);
                        assert_eq!(
                            decl_name_str(ast, owner),
                            owner_name,
                            "{tag} keys={keys}: wrong owner for '{text}' on '{needle}'"
                        );
                        if keys {
                            let g = refs.selection_group(ast, &ix, id).unwrap_or_else(|gap| {
                                panic!("{tag}: unexpected gap {gap:?} on '{needle}' '{text}'")
                            });
                            assert_eq!(
                                g.part.expect("part").span.part,
                                expected_part,
                                "{tag}: wrong part on '{needle}' '{text}'"
                            );
                            assert_eq!(
                                g.twins.len(),
                                expected_twins,
                                "{tag}: wrong twin count on '{needle}' '{text}'"
                            );
                            assert_eq!(
                                refs.selection_coverage(ast, &ix, id),
                                SelectionCoverage::Complete,
                                "{tag}: expected Complete on '{needle}' '{text}'"
                            );
                        }
                    }
                }

                // Owned-namespace qualified name: BOTH `nns` (`lib`, `tr`) and `value_type`
                // entries resolve to `owned_ns_qual` via `holders` -> `prototype_param_owner`.
                for (text, role) in [("lib", RefRole::Nns), ("tr", RefRole::Nns), ("value_type", RefRole::Type)] {
                    let rows = entries_on("void owned_ns_qual(", text);
                    assert_eq!(rows.len(), 1);
                    let (id, row) = rows[0];
                    assert_eq!(row.role, role);
                    let enc = row.enclosing.expect("proto param");
                    assert_eq!(ast.decls.get(enc).kind(), DeclKind::ParmVar);
                    assert!(refs.prototype_param_owner(enc).is_some());
                    assert_eq!(decl_name_str(ast, resolved_owner_via_holders(ast, refs, id)), "owned_ns_qual");
                }

                // (b) Default template argument shapes (unique part on first decl; spliced-pattern)
                let expected_defaults: &[(&str, &str, &str)] = &[
                    ("bool def_fn_tmpl(", "declval", "def_fn_tmpl"),
                    ("bool def_fn_tmpl(", "*", "def_fn_tmpl"),
                    ("struct DefClassTmpl {};", "declval", "DefClassTmpl"),
                    ("struct DefClassTmpl {};", "*", "DefClassTmpl"),
                    ("int def_var_tmpl = 0;", "declval", "def_var_tmpl"),
                    ("int def_var_tmpl = 0;", "*", "def_var_tmpl"),
                    ("using DefAliasTmpl = Pred;", "declval", "DefAliasTmpl"),
                    ("using DefAliasTmpl = Pred;", "*", "DefAliasTmpl"),
                    ("void trailing_ret_targ()", "value_type", "trailing_ret_targ"),
                    ("void noexcept_targ()", "declval", "noexcept_targ"),
                    ("void noexcept_targ()", "*", "noexcept_targ"),
                    ("void member_def_targ();", "declval", "member_def_targ"),
                    ("void member_def_targ();", "*", "member_def_targ"),
                    ("void redecl_tmpl(int (*Compare)(const typename std::iterator_traits<T>::value_type *), Pred p);", "declval", "redecl_tmpl"),
                    ("void redecl_tmpl(int (*Compare)(const typename std::iterator_traits<T>::value_type *), Pred p);", "*", "redecl_tmpl"),
                ];
                let spliced = SelectionCoverage::Incomplete(CoverageGap::Uncovered {
                    kind: Uncovered::SplicedPattern,
                });
                for &(decl_needle, text, owner_name) in expected_defaults {
                    // The template head is on the line immediately preceding `decl_needle`.
                    let head_ln = line_of(decl_needle) - 1;
                    let matched: Vec<_> = refs
                        .iter()
                        .filter(|(_, r)| {
                            fe.sm.line_col(r.range.lo).is_some_and(|lc| lc.line == head_ln)
                                && fe.sm.span_text(r.range) == Some(text)
                        })
                        .collect();
                    assert!(
                        !matched.is_empty(),
                        "{tag} keys={keys}: missing '{text}' on template head before '{decl_needle}'"
                    );
                    for (id, _) in matched {
                        let owner = resolved_owner_via_holders(ast, refs, id);
                        assert_eq!(
                            decl_name_str(ast, owner),
                            owner_name,
                            "{tag} keys={keys}: wrong owner for default template arg '{text}' on '{owner_name}'"
                        );
                        if keys {
                            let g = refs.selection_group(ast, &ix, id).unwrap_or_else(|gap| {
                                panic!("{tag}: unexpected gap {gap:?} on default arg '{owner_name}' '{text}'")
                            });
                            assert_eq!(g.part.expect("part").span.part, RegionPart::DefaultArg);
                            assert!(g.twins.is_empty(), "{tag}: default arg must be unique part");
                            assert_eq!(refs.selection_coverage(ast, &ix, id), spliced);
                        }
                    }
                }

                // Lambda parameter, nested fn-ptr inside lambda, and generic lambda in default arguments
                for (needle, expected_fn_name) in [
                    ("void lam_param_def(", "lam_param_def"),
                    ("void lam_nested_fnptr_def(", "lam_nested_fnptr_def"),
                    ("void glam_def(", "glam_def"),
                ] {
                    for (id, _) in entries_on(needle, "value_type") {
                        let op = resolved_owner_via_holders(ast, refs, id);
                        let op_pat = ast.template_info(op).and_then(|i| i.pattern).unwrap_or(op);
                        let closure = ast.decls.get(op_pat).ctx().expect("lambda closure class");
                        let closure_owner = ast.closure_owner(closure).expect("closure owner");
                        let outer_fn = if ast.decls.get(closure_owner).kind() == DeclKind::ParmVar {
                            ast.decls.get(closure_owner).ctx().expect("parm fn")
                        } else {
                            closure_owner
                        };
                        let outer_tmpl = ast.described_template(outer_fn).unwrap_or(outer_fn);
                        assert_eq!(
                            decl_name_str(ast, outer_tmpl),
                            expected_fn_name,
                            "{tag} keys={keys}: wrong enclosing template for lambda '{needle}'"
                        );
                        if keys {
                            let g = refs.selection_group(ast, &ix, id).expect("lambda group");
                            assert_eq!(
                                g.part.expect("part").span.part,
                                RegionPart::FunctionDefault
                            );
                            assert_eq!(
                                refs.selection_coverage(ast, &ix, id),
                                SelectionCoverage::Complete
                            );
                        }
                    }
                }
            })
            .unwrap();
            assert!(fe_out.value.is_some(), "{tag} keys={keys}: front-end failed: {fe_out:?}");
        }
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers both PCH snapshot and BMI declaration-image round-trips"
)]
fn nested_prototype_param_pch_and_module_round_trip() {
    use kiln_ast::written_refs::REF_DEPENDENT;
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("selection-coverage-nested-proto-carry");
    let hdr = "\
namespace std {
template <class It> struct iterator_traits { using value_type = int; };
template <class T> T &&declval() noexcept;
}
namespace lib { struct early {}; }
namespace lib {
template <class IteratorTy>
void sort1(IteratorTy a, IteratorTy b,
           int (*Compare)(const typename std::iterator_traits<IteratorTy>::value_type *,
                          const typename std::iterator_traits<IteratorTy>::value_type *)) {}

template <typename IterTy,
          typename Pred = bool (*)(const decltype(*std::declval<IterTy>()) &)>
bool has_n(IterTy &&b, IterTy &&e, unsigned n, Pred &&p) { return true; }

template <class T>
void redecl_cb(int (*Compare)(const typename std::iterator_traits<T>::value_type *));
template <class T>
void redecl_cb(int (*Compare)(const typename std::iterator_traits<T>::value_type *)) {}
}
";
    let pch_use = "int anchor = 0;\n";
    let mod_src = "\
export module nested_proto_mod;
export namespace std {
template <class It> struct iterator_traits { using value_type = int; };
}
export namespace lib { struct early {}; }
export namespace lib {
template <class IteratorTy>
void sort1(IteratorTy a, IteratorTy b,
           int (*Compare)(const typename std::iterator_traits<IteratorTy>::value_type *,
                          const typename std::iterator_traits<IteratorTy>::value_type *)) {}
template <typename IterTy,
          typename Pred = bool (*)(const typename std::iterator_traits<IterTy>::value_type *)>
bool has_t(IterTy &&b, Pred &&p) { return true; }
}
";
    let mod_use = "import nested_proto_mod;\nint anchor = 0;\n";

    std::fs::write(dir.join("nested.hpp"), hdr).unwrap();
    std::fs::write(dir.join("pch_use.cpp"), pch_use).unwrap();
    std::fs::write(dir.join("nested_proto_mod.cppm"), mod_src).unwrap();
    std::fs::write(dir.join("mod_use.cpp"), mod_use).unwrap();

    // 1. PCH build, snapshot check, dump parity, and front-end API check.
    let build_pch = kiln(
        &dir,
        &[
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-header",
            "nested.hpp",
            "-o",
            "nested.pch",
        ],
    );
    assert!(
        build_pch.status.success(),
        "pch build failed:\n{}",
        String::from_utf8_lossy(&build_pch.stderr)
    );

    let check_pch = kiln(
        &dir,
        &[
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            "nested.pch",
            "-fsyntax-only",
            "pch_use.cpp",
        ],
    );
    assert!(
        check_pch.status.success(),
        "pch check failed:\n{}",
        String::from_utf8_lossy(&check_pch.stderr)
    );

    for flag in ["-fkiln-dump-written-refs", "-fkiln-dump-selection-coverage"] {
        let restored = kiln(
            &dir,
            &[
                "--target=aarch64-unknown-linux-gnu",
                "-std=c++20",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                flag,
                "-fkiln-pch-snapshot=load",
                "-include-pch",
                "nested.pch",
                "-fsyntax-only",
                "pch_use.cpp",
            ],
        );
        assert!(
            restored.status.success(),
            "restored {flag}:\n{}",
            String::from_utf8_lossy(&restored.stderr)
        );
        let direct = kiln(
            &dir,
            &[
                "--target=aarch64-unknown-linux-gnu",
                "-std=c++20",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                flag,
                "-include",
                "nested.hpp",
                "-fsyntax-only",
                "pch_use.cpp",
            ],
        );
        assert!(
            direct.status.success(),
            "direct {flag}:\n{}",
            String::from_utf8_lossy(&direct.stderr)
        );
        let restored_out = String::from_utf8(restored.stdout).unwrap();
        let direct_out = String::from_utf8(direct.stdout).unwrap();
        assert_eq!(restored_out, direct_out, "restored PCH {flag} differed from direct -include");
        if flag == "-fkiln-dump-selection-coverage" {
            for pos in positions(hdr, "value_type *") {
                let key = format!("nested.hpp:{pos}");
                let lines = section(&restored_out, &key);
                assert_eq!(lines.len(), 1, "missing restored coverage at {key}\n{restored_out}");
                assert!(
                    lines[0].starts_with("complete part=ParamType["),
                    "wrong restored coverage at {key}: {}\n{restored_out}",
                    lines[0]
                );
            }
            for pos in
                positions(hdr, "declval<IterTy>").into_iter().chain(positions(hdr, "*std::declval"))
            {
                let key = format!("nested.hpp:{pos}");
                assert_eq!(
                    section(&restored_out, &key),
                    vec![
                        "incomplete(uncovered(spliced-pattern)) part=DefaultArg[1] rows=0"
                            .to_owned()
                    ],
                    "wrong restored default-arg coverage at {key}\n{restored_out}"
                );
            }
        }
    }

    // 2. Module declaration image (BMI) round-trip.
    let build_mod = kiln(
        &dir,
        &[
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "nested_proto_mod.cppm",
            "-o",
            "nested_proto_mod.pcm",
        ],
    );
    assert!(
        build_mod.status.success(),
        "module build failed:\n{}",
        String::from_utf8_lossy(&build_mod.stderr)
    );

    let use_mod = kiln(
        &dir,
        &[
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "-v",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-selection-coverage",
            "-fkiln-bmi-image",
            "-fmodule-file=nested_proto_mod=nested_proto_mod.pcm",
            "mod_use.cpp",
        ],
    );
    let mod_err = String::from_utf8(use_mod.stderr).unwrap();
    assert!(use_mod.status.success(), "module import failed:\n{mod_err}");
    assert!(
        mod_err.contains("imported 'nested_proto_mod' from its declaration image"),
        "expected declaration image import:\n{mod_err}"
    );
    let pcm_path = dir.join("nested_proto_mod.pcm");
    let mod_use_path = dir.join("mod_use.cpp");
    let mod_fe_args = [
        "--target=aarch64-unknown-linux-gnu",
        "-std=c++20",
        "-fkiln-bmi-image",
        &format!("-fmodule-file=nested_proto_mod={}", pcm_path.display()),
        "-fsyntax-only",
        mod_use_path.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let mut mod_opts = FrontEndOptions::default();
    mod_opts.written_refs = true;
    mod_opts.written_ref_keys = true;
    let mod_fe = run_front_end("kiln++", &mod_fe_args, mod_opts, |fe| {
        let ast = fe.ast;
        let refs = &ast.written_refs;
        let ix = refs.selection_coverage_index(ast, fe.sm);
        assert!(refs.selection_partition_faults(ast, &ix).is_empty());
        let deps: Vec<_> = refs.iter().filter(|(_, r)| r.flags & REF_DEPENDENT != 0).collect();
        assert_eq!(deps.len(), 3);
        let mut names: Vec<String> = deps
            .into_iter()
            .map(|(id, _)| decl_name_str(ast, resolved_owner_via_holders(ast, refs, id)))
            .collect();
        names.sort();
        assert_eq!(names, vec!["has_t", "sort1", "sort1"]);
    })
    .unwrap();
    assert!(mod_fe.value.is_some(), "BMI front-end check failed: {mod_fe:?}");
}

#[test]
fn nested_prototype_param_instantiated_twins_and_defaults() {
    let dir = scratch("selection-coverage-nested-proto-inst");
    let src = "\
namespace std {
template <class It> struct iterator_traits { using value_type = int; };
template <class T> T &&declval() noexcept;
}
namespace lib {
struct early {};
template <class It> struct tr { using value_type = int; };
struct Tag { int x; };
constexpr int operator*(Tag t) { return t.x; }
}
namespace lib {
template <class IteratorTy>
void sort1(IteratorTy a, IteratorTy b,
           int (*Compare)(const typename std::iterator_traits<IteratorTy>::value_type *,
                          const typename std::iterator_traits<IteratorTy>::value_type *)) {}

template <typename IterTy,
          typename Pred = bool (*)(const decltype(*std::declval<IterTy>()) &)>
bool has_n(IterTy &&b, IterTy &&e, unsigned n, Pred &&p = nullptr) { return true; }

template <class T>
void redecl_cb(int (*Compare)(const typename std::iterator_traits<T>::value_type *));
template <class T>
void redecl_cb(int (*Compare)(const typename std::iterator_traits<T>::value_type *)) {}

template <class T>
void owned_ns_qual(int (*Compare)(const typename lib::tr<T>::value_type *)) {}

int cmp2(const int *, const int *) { return 0; }
int cmp1(const int *) { return 0; }

void use() {
  int a = 0, b = 1;
  sort1(&a, &b, cmp2);
  Tag t{1};
  has_n(t, t, 1);
  redecl_cb<int>(cmp1);
  owned_ns_qual<int>(cmp1);
}
}
";
    std::fs::write(dir.join("inst.cpp"), src).unwrap();
    let out = kiln(
        &dir,
        &[
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-selection-coverage",
            "inst.cpp",
        ],
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "instantiated verify failed:\n{stderr}");
    assert!(stderr.is_empty(), "unexpected diagnostics:\n{stderr}");
    let dump = String::from_utf8(out.stdout).unwrap();
    for pos in positions(src, "value_type *") {
        let lines = section(&dump, &pos);
        assert_eq!(lines.len(), 1, "missing coverage at {pos}\n{dump}");
        assert!(
            lines[0].starts_with("complete part=ParamType[") && !lines[0].ends_with(" rows=0"),
            "expected complete with rows at {pos}: {}\n{dump}",
            lines[0]
        );
    }
    for pos in positions(src, "declval<IterTy>").into_iter().chain(positions(src, "*std::declval"))
    {
        assert_eq!(
            section(&dump, &pos),
            vec!["incomplete(uncovered(spliced-pattern)) part=DefaultArg[1] rows=1".to_owned()],
            "expected DefaultArg[1] rows=1 at {pos}\n{dump}"
        );
    }
}

/// Declarations of a namespace, a function found by argument-dependent
/// lookup and one found at the definition, for a class head's `ok(T{})`.
const REPEATED_HEAD: &str = "namespace n { struct X { using x = int; }; constexpr bool ok(X) { return true; } }\n\
    constexpr bool ok(int) { return true; }\n";

/// Out-of-class forms: name, text after [`REPEATED_HEAD`], the name asked
/// for, and for each place it is written the expected answer. `#n` stands for
/// the position of the `n`th place, from 0.
///
/// No head has a constant non-type argument in a concept-id
/// (`Sized<T, 1>`): such a head is not yet matched with its class's.
const REPEATED_HEADS: &[(&str, &str, &str, &[&str])] = &[
    (
        "member_function",
        "template<class T> requires (ok(T{})) struct G { void m(); };\n\
         template<class T> requires (ok(T{})) void G<T>::m() {}\n\
         void use() { G<n::X>{}.m(); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "every_kind_of_member",
        "template<class T> requires (ok(T{})) struct G {\n\
           G(); ~G(); operator T(); static int s; struct N; enum E : int; enum class C;\n\
         };\n\
         template<class T> requires (ok(T{})) G<T>::G() {}\n\
         template<class T> requires (ok(T{})) G<T>::~G() {}\n\
         template<class T> requires (ok(T{})) G<T>::operator T() { return {}; }\n\
         template<class T> requires (ok(T{})) int G<T>::s = 1;\n\
         template<class T> requires (ok(T{})) struct G<T>::N { int i; };\n\
         template<class T> requires (ok(T{})) enum G<T>::E : int { e };\n\
         template<class T> requires (ok(T{})) enum class G<T>::C { c };\n\
         G<n::X> u;\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1,#2,#3,#4,#5,#6,#7 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "member_of_a_member_class",
        "template<class T> requires (ok(T{})) struct G { struct N { void m(); }; };\n\
         template<class T> requires (ok(T{})) void G<T>::N::m() {}\n\
         void use() { G<n::X>::N{}.m(); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "trailing_clause_of_the_member",
        "template<class T> requires (ok(T{})) struct G { void m() requires (ok(T{})); };\n\
         template<class T> requires (ok(T{})) void G<T>::m() requires (ok(T{})) {}\n\
         void use() { G<n::X>{}.m(); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#2 rows=2",
            "complete part=Constraint[0] twins=#3 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
            "complete part=Constraint[0] twins=#1 rows=2",
        ],
    ),
    (
        "abbreviated_member",
        "template<class T> requires (ok(T{})) struct G { void m(auto); };\n\
         template<class T> requires (ok(T{})) void G<T>::m(auto) {}\n\
         void use() { G<n::X>{}.m(1); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "member_template_head_of_the_class",
        "template<class T> requires (ok(T{})) struct G {\n\
           template<class U> requires (ok(U{})) void m(U);\n\
         };\n\
         template<class T> requires (ok(T{})) template<class U> requires (ok(U{}))\n\
         void G<T>::m(U) {}\n\
         void use() { G<n::X>{}.m(n::X{}); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "member_template_head_of_its_own",
        "template<class T> requires (ok(T{})) struct G {\n\
           template<class U> requires (ok(U{})) void m(U);\n\
         };\n\
         template<class T> requires (ok(T{})) template<class U> requires (ok(U{}))\n\
         void G<T>::m(U) {}\n\
         void use() { G<n::X>{}.m(n::X{}); }\n",
        "ok(U",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=Constraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "two_repeated_heads",
        "template<class T> struct G { template<class U> requires (ok(U{})) struct N { void m(); }; };\n\
         template<class T> template<class U> requires (ok(U{})) void G<T>::N<U>::m() {}\n\
         void use() { G<n::X>::N<n::X>{}.m(); }\n",
        "ok(U",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[1] twins=#0 rows=2",
        ],
    ),
    (
        "member_variable_template",
        "template<class T> requires (ok(T{})) struct G { template<class U> static int s; };\n\
         template<class T> requires (ok(T{})) template<class U> int G<T>::s = 1;\n\
         int use() { return G<n::X>::s<int>; }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "member_partial_specialization",
        "template<class T> requires (ok(T{})) struct G { template<class U> struct N {}; };\n\
         template<class T> requires (ok(T{})) template<class U> struct G<T>::N<U*> {};\n\
         G<n::X>::N<int*> u;\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "partial_specialization",
        "template<class T> struct G {};\n\
         template<class T> requires (ok(T{})) struct G<T*> { void m(); };\n\
         template<class T> requires (ok(T{})) void G<T*>::m() {}\n\
         void use() { G<n::X*>{}.m(); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "class_declared_twice",
        "template<class T> requires (ok(T{})) struct G;\n\
         template<class T> requires (ok(T{})) struct G { void m(); };\n\
         template<class T> requires (ok(T{})) void G<T>::m() {}\n\
         void use() { G<n::X>{}.m(); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1,#2 rows=2",
            "complete part=Constraint[0] twins=#0,#2 rows=2",
            "complete part=EnclosingConstraint[0] twins=#1,#0 rows=2",
        ],
    ),
    (
        "explicit_specialization_of_a_member",
        "template<class T> requires (ok(T{})) struct G { void m(); };\n\
         template<class T> requires (ok(T{})) void G<T>::m() {}\n\
         template<> void G<n::X>::m() {}\n\
         void use() { G<n::X>{}.m(); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "type_constraint",
        "template<class T, class U> concept C = true;\n\
         template<C<typename n::X::x> T, C<decltype(ok(T{}))> U> struct G { void m(); };\n\
         template<C<typename n::X::x> T, C<decltype(ok(T{}))> U> void G<T, U>::m() {}\n\
         void use() { G<n::X, int>{}.m(); }\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "non_type_parameter",
        "template<class T, typename T::x V> struct G { void m(); };\n\
         template<class T, typename T::x V> void G<T, V>::m() {}\n\
         void use() { G<n::X, 1>{}.m(); }\n",
        "x V",
        &[
            "incomplete(uncovered(spliced-pattern)) part=NttpType[1] twins=#1 rows=2",
            "incomplete(uncovered(spliced-pattern)) part=EnclosingNttpType[0] twins=#0 rows=2",
        ],
    ),
    (
        "template_template_parameter",
        "template<int> struct A {};\n\
         template<class T, template<typename T::x> class U> struct G { void m(); };\n\
         template<class T, template<typename T::x> class U> void G<T, U>::m() {}\n\
         void use() { G<n::X, A>{}.m(); }\n",
        "x> class",
        &[
            "incomplete(uncovered(spliced-pattern)) part=TtpParams[1] twins=#1 rows=1",
            "incomplete(uncovered(spliced-pattern)) part=EnclosingTtpParams[0] twins=#0 rows=1",
        ],
    ),
    (
        "befriended_member",
        "template<class T> requires (ok(T{})) struct G { void m(); };\n\
         struct F { template<class U> requires (ok(U{})) friend void G<U>::m(); };\n\
         template<class T> requires (ok(T{})) void G<T>::m() {}\n\
         void use() { G<n::X>{}.m(); }\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // An equivalent head that is not written with the same names has no pair.
    (
        "overload_added_before_the_copy",
        "template<class T> requires (ok(T{})) struct G { void m(); };\n\
         constexpr bool ok(long) { return true; }\n\
         template<class T> requires (ok(T{})) void G<T>::m() {}\n\
         void use() { G<n::X>{}.m(); }\n",
        "ok(T",
        &["incomplete(open-group(found@#1))", "incomplete(open-group(found@#1))"],
    ),
    (
        "another_name_for_a_type",
        "using I = int; using J = int;\n\
         template<class T> requires (ok(T{}) && sizeof(I) > 1) struct G { void m(); };\n\
         template<class T> requires (ok(T{}) && sizeof(J) > 1) void G<T>::m() {}\n\
         void use() { G<n::X>{}.m(); }\n",
        "ok(T",
        &["incomplete(open-group(shape))", "incomplete(open-group(shape))"],
    ),
    (
        "another_name_for_a_parameter",
        "template<class T> using Id = T;\n\
         template<class T> requires (ok(T{}) && sizeof(T) > 0) struct G { void m(); };\n\
         template<class T> requires (ok(T{}) && sizeof(Id<T>) > 0) void G<T>::m() {}\n\
         void use() { G<n::X>{}.m(); }\n",
        "ok(T",
        &["incomplete(open-group(not-equivalent))", "incomplete(open-group(not-equivalent))"],
    ),
    // The definition repeats the head of the specialized member template.
    (
        "specialized_member_template_nttp",
        "template<class T> struct G { template<class U, typename U::x V> struct I { void m(); }; };\n\
         template<> template<class U, typename U::x V> struct G<int>::I { void m(); };\n\
         template<> template<class U, typename U::x V> void G<int>::I<U, V>::m() {}\n\
         void use() { G<int>::I<n::X, 1>{}.m(); }\n",
        "x V",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    (
        "specialized_member_template_ttp",
        "template<int> struct W {};\n\
         template<class T> struct G { template<class U, template<typename U::x> class Z> struct I { void m(); }; };\n\
         template<> template<class U, template<typename U::x> class Z> struct G<int>::I { void m(); };\n\
         template<> template<class U, template<typename U::x> class Z> void G<int>::I<U, Z>::m() {}\n\
         void use() { G<int>::I<n::X, W>{}.m(); }\n",
        "x> class",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
];

/// [temp.mem]/1, [temp.over.link]/6: a declaration outside its class repeats
/// the heads of the enclosing class templates. The class's site names every
/// copy, a copy names the class's sites, and both have the class's rows.
#[test]
fn repeated_class_heads_pair_with_the_class() {
    check_site_table("selection-coverage-repeated-heads", REPEATED_HEADS);
}

/// Checks each program of `table` after [`REPEATED_HEAD`] at both levels.
/// `#1` in an answer is the position of the program's second site, and
/// `key-account` names the unit's first key.
fn check_site_table(dir: &str, table: &[(&str, &str, &str, &[&str])]) {
    let dir = scratch(dir);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for &(name, text, needle, expected) in table {
            let source = format!("{REPEATED_HEAD}{text}");
            let file = format!("{name}.cpp");
            std::fs::write(dir.join(&file), &source).unwrap();
            let out = kiln(
                &dir,
                &[
                    compat,
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-selection-coverage",
                    &file,
                ],
            );
            assert!(
                out.status.success(),
                "{compat} {name}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            let sites = positions(&source, needle);
            assert_eq!(sites.len(), expected.len(), "{name}");
            for (site, want) in sites.iter().zip(expected) {
                let want = sites
                    .iter()
                    .enumerate()
                    .fold((*want).to_owned(), |want, (n, at)| want.replace(&format!("#{n}"), at))
                    .replace("(key-account)", "(key-account#0)");
                assert_eq!(section(&dump, site), [want], "{compat} {name} {site}\n{dump}");
            }
        }
    }
}

/// The two reported programs: a variable template of the library, and a call
/// that also is the member's trailing requires-clause.
#[test]
fn repeated_class_heads_of_the_reports() {
    let dir = scratch("selection-coverage-repeated-heads-reports");
    let library = "#include <type_traits>\n\
        template <class T> requires (std::is_integral_v<T>) struct G { void m(); };\n\
        template <class T> requires (std::is_integral_v<T>) void G<T>::m() {}\n";
    let call = "namespace n { struct X{}; constexpr bool g(X){return true;} }\n\
        template<class T> requires (g(T{}))\n\
        struct S { bool m() requires (g(T{})); };\n\
        template<class T> requires (g(T{}))\n\
        bool S<T>::m() requires (g(T{})) { return true; }\n\
        bool b = S<n::X>{}.m();\n";
    std::fs::write(dir.join("library.cpp"), library).unwrap();
    std::fs::write(dir.join("call.cpp"), call).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (file, lines) in [
            ("library.cpp", &[][..]),
            (
                "call.cpp",
                &[
                    ("2:29", "complete part=Constraint[0] twins=4:29 rows=2"),
                    ("3:31", "complete part=Constraint[0] twins=5:26 rows=2"),
                    ("4:29", "complete part=EnclosingConstraint[0] twins=2:29 rows=2"),
                    ("5:26", "complete part=Constraint[0] twins=3:31 rows=2"),
                ],
            ),
        ] {
            let out = kiln(
                &dir,
                &[
                    compat,
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-written-refs",
                    "-fkiln-dump-selection-coverage",
                    file,
                ],
            );
            assert!(
                out.status.success(),
                "{compat} {file}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let dump = String::from_utf8(out.stdout).unwrap();
            for &(site, want) in lines {
                assert_eq!(section(&dump, site), [want], "{compat} {file} {site}\n{dump}");
            }
        }
    }
}

/// A head that is not equivalent to the class's keeps its diagnostic.
#[test]
fn a_different_repeated_head_is_diagnosed() {
    let dir = scratch("selection-coverage-repeated-heads-mismatch");
    let class = "namespace n { constexpr bool ok(int) { return true; } }\n\
        constexpr bool other(int) { return true; }\n\
        template<class T> requires (ok(T{})) struct G {\n\
          void m(); static int s; struct N; enum E : int;\n\
          template<class U> void t(U);\n\
        };\n";
    for member in [
        "void G<T>::m() {}",
        "int G<T>::s = 1;",
        "struct G<T>::N {};",
        "enum G<T>::E : int { e };",
        "template<class U> void G<T>::t(U) {}",
    ] {
        std::fs::write(
            dir.join("mismatch.cpp"),
            format!("{class}template<class T> requires (other(T{{}})) {member}\n"),
        )
        .unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let out = kiln(
                &dir,
                &[
                    compat,
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-selection-coverage",
                    "mismatch.cpp",
                ],
            );
            let diagnostic = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success(), "{compat} {member}");
            assert!(
                diagnostic.contains(
                    "mismatch.cpp:7:28: error: requires clause differs in template redeclaration"
                ),
                "{compat} {member}: {diagnostic}"
            );
            assert!(!diagnostic.contains("written-refs"), "{compat} {member}: {diagnostic}");
        }
    }
}

/// A prefix and a module carry the copies: the answers are the textual ones,
/// also with the class in the prefix and the members in the main file.
#[test]
fn prefix_and_module_carry_repeated_class_heads() {
    let dir = scratch("selection-coverage-repeated-heads-carry");
    let class = "namespace n { struct X {}; constexpr bool ok(X) { return true; } }\n\
        template<class T> requires (ok(T{})) struct G {\n\
          void m();\n\
          template<class U> requires (ok(U{})) struct N;\n\
        };\n";
    let members = "template<class T> requires (ok(T{})) void G<T>::m() {}\n\
        template<class T> requires (ok(T{})) template<class U> requires (ok(U{}))\n\
        struct G<T>::N { int i; };\n";
    let use_ = "void use() { G<n::X>{}.m(); G<n::X>::N<n::X> u{}; }\n";
    std::fs::write(dir.join("class.hpp"), class).unwrap();
    std::fs::write(dir.join("both.hpp"), format!("{class}{members}")).unwrap();
    std::fs::write(dir.join("class_main.cpp"), format!("{members}{use_}")).unwrap();
    std::fs::write(dir.join("both_main.cpp"), use_).unwrap();
    std::fs::write(
        dir.join("lib.cppm"),
        format!("export module lib;\nexport {{\n{class}}}\n{members}"),
    )
    .unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import lib;\n{use_}")).unwrap();
    std::fs::write(
        dir.join("image.cppm"),
        "export module image;\n\
         export struct X { using x = int; };\n\
         export template<class T, typename T::x V> struct G { void m(); };\n\
         template<class T, typename T::x V> void G<T, V>::m() {}\n",
    )
    .unwrap();
    std::fs::write(dir.join("import_image.cpp"), "import image;\nvoid use() { G<X, 1>{}.m(); }\n")
        .unwrap();
    let coverage = |args: &[&str]| {
        let mut all = vec!["-fsyntax-only", "-fkiln-dump-selection-coverage"];
        all.extend_from_slice(args);
        let out = kiln(&dir, &all);
        let diagnostic = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {diagnostic}");
        let dump = String::from_utf8(out.stdout).unwrap();
        let mut lines: Vec<String> =
            dump.lines().filter(|l| l.starts_with("coverage  ")).map(str::to_owned).collect();
        lines.sort();
        (lines, diagnostic)
    };
    let make = |args: &[&str]| {
        let out = kiln(&dir, args);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let keys = "-fkiln-written-ref-keys";
        for (header, main) in [("class.hpp", "class_main.cpp"), ("both.hpp", "both_main.cpp")] {
            make(&[compat, keys, "-x", "c++-header", header, "-o", "p.pch"]);
            let (restored, why) = coverage(&[compat, "-v", "-include-pch", "p.pch", main]);
            assert!(why.contains("matches; restoring it"), "{why}");
            let (textual, _) = coverage(&[compat, keys, "-include", header, main]);
            assert_eq!(restored, textual, "{compat} {header}");
            assert_eq!(
                textual.iter().filter(|l| l.contains(" part=EnclosingConstraint[0] ")).count(),
                2,
                "{textual:?}"
            );
            assert!(textual.iter().all(|l| l.contains("  complete part=")), "{textual:?}");
        }
        let import = |module: &str, use_: &str| {
            let image = [compat, keys, "-fkiln-bmi-image"];
            let (source, file) = (format!("{module}.cppm"), format!("{module}.pcm"));
            let mut build = image.to_vec();
            build.extend(["--precompile", "-x", "c++-module", &source, "-o", &file]);
            make(&build);
            let of_module = format!("-fmodule-file={module}={file}");
            let mut read = image.to_vec();
            read.extend(["-v", &of_module, use_]);
            coverage(&read)
        };
        // An image holds no expression of a class's head: this module is
        // imported by its source.
        let (imported, _) = import("lib", "import.cpp");
        let at = |line: u32, col: u32| format!("lib.cppm:{line}:{col}");
        let expected = [
            (at(4, 29), format!("part=Constraint[0] twins={},{} rows=2", at(9, 29), at(10, 29))),
            (at(6, 29), format!("part=Constraint[0] twins={} rows=2", at(10, 66))),
            (at(9, 29), format!("part=EnclosingConstraint[0] twins={} rows=2", at(4, 29))),
            (at(10, 29), format!("part=EnclosingConstraint[0] twins={} rows=2", at(4, 29))),
            (at(10, 66), format!("part=Constraint[0] twins={} rows=2", at(6, 29))),
        ]
        .map(|(site, rest)| format!("coverage  {site}  complete {rest}"));
        for line in expected {
            assert!(imported.contains(&line), "{compat}: {line}\n{imported:#?}");
        }
        // A dependent type is carried, and with it both parts and their pair.
        let (imported, why) = import("image", "import_image.cpp");
        assert!(why.contains("imported 'image' from its declaration image"), "{why}");
        let gap = "incomplete(uncovered(module-image-pattern))";
        for line in [
            format!(
                "coverage  image.cppm:3:38  {gap} part=NttpType[1] twins=image.cppm:4:31 rows=2"
            ),
            format!(
                "coverage  image.cppm:4:31  {gap} part=EnclosingNttpType[0] twins=image.cppm:3:38 rows=2"
            ),
        ] {
            assert!(imported.contains(&line), "{compat}: {line}\n{imported:#?}");
        }
    }
}

/// Members whose declaration is written a second time: by a qualified friend
/// with a template head, by the explicit specialization of a member template,
/// and, from `ok_` on, by the other places of the spec's table (spec/ast.md
/// §18.19 "Members repeated without a pair"); the columns are those of
/// [`REPEATED_HEADS`]. A member with another name stays `complete`.
const REPEATED_MEMBERS: &[(&str, &str, &str, &[&str])] = &[
    (
        "friend_function",
        "template<class T> struct A {\n\
         static auto g(T) -> decltype(ok(T{})) { return true; }\n\
         static auto h(T) -> decltype(ok(T{})) { return true; }\n\
         };\n\
         class B { template<class T> friend auto A<T>::g(T) -> decltype(ok(T{})); };\n\
         bool u = A<n::X>::g(n::X{}) && A<n::X>::h(n::X{});\n",
        "ok(T{}",
        &[
            "incomplete(open-group(no-region))",
            "complete part=ReturnType[0] rows=1",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_after_the_use",
        "template<class T> struct A { static auto g(T) -> decltype(ok(T{})) { return true; } };\n\
         bool u = A<n::X>::g(n::X{});\n\
         class B { template<class T> friend auto A<T>::g(T) -> decltype(ok(T{})); };\n",
        "ok(T{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_trailing_clause",
        "template<class T> struct A { template<class U> static int g(U) requires (ok(U{})); };\n\
         class B { template<class T> template<class U> friend int A<T>::g(U) requires (ok(U{})); };\n\
         template<class T> template<class U> int A<T>::g(U) requires (ok(U{})) { return 0; }\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    (
        "friend_defined_in_class",
        "template<class T> struct A { template<class U> static int g(U) requires (ok(U{})) { return 0; } };\n\
         class B { template<class T> template<class U> friend int A<T>::g(U) requires (ok(U{})); };\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_head_clause",
        "template<class T> struct A { template<class U> requires (ok(U{})) static int g(U) { return 0; } };\n\
         class B { template<class T> template<class U> requires (ok(U{})) friend int A<T>::g(U); };\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_constructor",
        "template<class T> struct A { template<class U> requires (ok(U{})) A(U) {} };\n\
         class B { template<class T> template<class U> requires (ok(U{})) friend A<T>::A(U); };\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_member_class",
        "template<class T> struct A { template<class U> requires (ok(U{})) struct N {}; };\n\
         class B { template<class T> template<class U> requires (ok(U{})) friend struct A<T>::N; };\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_of_nested_class",
        "template<class T> struct A {\n\
         struct N { static auto g(T) -> decltype(ok(T{})) { return true; } };\n\
         static auto g(T) -> decltype(ok(T{})) { return true; }\n\
         };\n\
         class B { template<class T> friend auto A<T>::N::g(T) -> decltype(ok(T{})); };\n",
        "ok(T{}",
        &[
            "incomplete(open-group(no-region))",
            "complete part=ReturnType[0] rows=0",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_of_partial",
        "template<class T, class V> struct A {\n\
         static auto g(T) -> decltype(ok(T{})) { return true; }\n\
         };\n\
         template<class T> struct A<T, int> {\n\
         static auto g(T) -> decltype(ok(T{})) { return true; }\n\
         };\n\
         class B { template<class T> friend auto A<T, int>::g(T) -> decltype(ok(T{})); };\n",
        "ok(T{}",
        &[
            "complete part=ReturnType[0] rows=0",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_one_overload",
        "template<class T> struct A {\n\
         static auto g(T) -> decltype(ok(T{})) { return true; }\n\
         static auto g(T, int) -> decltype(ok(T{})) { return true; }\n\
         };\n\
         class B { template<class T> friend auto A<T>::g(T) -> decltype(ok(T{})); };\n",
        "ok(T{}",
        &[
            "incomplete(open-group(no-region))",
            "complete part=ReturnType[0] rows=0",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "friend_no_overload_known",
        "template<class T> struct A {\n\
         template<class U> static auto g(U) -> decltype(ok(U{})) { return true; }\n\
         template<class U> static auto g(U, int) -> decltype(ok(U{})) { return true; }\n\
         template<class U> static auto h(U) -> decltype(ok(U{})) { return true; }\n\
         };\n\
         template<class T> class B { template<class U> friend auto A<T>::g(U) -> decltype(ok(U{})); };\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl))",
        ],
    ),
    (
        "friend_no_overload_instantiated",
        "template<class T> struct A {\n\
         template<class U> static auto g(U) -> decltype(ok(U{})) { return true; }\n\
         template<class U> static auto g(U, int) -> decltype(ok(U{})) { return true; }\n\
         };\n\
         template<class T> class B { template<class U> friend auto A<T>::g(U) -> decltype(ok(U{})); };\n\
         B<int> b;\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl))",
        ],
    ),
    (
        "friend_and_explicit_class",
        "template<class T> struct A { template<class U> static auto g(U) -> decltype(ok(U{})) { return true; } };\n\
         template<> struct A<char> { template<class U> static auto g(U) -> decltype(ok(U{})) { return true; } };\n\
         class B { template<class T> template<class U> friend auto A<T>::g(U) -> decltype(ok(U{})); };\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "specialization",
        "template<class T> struct A {\n\
         template<class U> static auto g(U) -> decltype(ok(U{})) { return true; }\n\
         template<class U> static auto h(U) -> decltype(ok(U{})) { return true; }\n\
         };\n\
         template<> template<class U> auto A<int>::g(U) -> decltype(ok(U{})) { return true; }\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "complete part=ReturnType[0] rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    (
        "specialization_clause",
        "template<class T> struct A { template<class U> requires (ok(U{})) static int g(U) { return 0; } };\n\
         template<> template<class U> requires (ok(U{})) int A<int>::g(U) { return 1; }\n",
        "ok(U{}",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    (
        "specialization_and_definition",
        "template<class T> struct A { template<class U> static auto g(U) -> decltype(ok(U{})); };\n\
         template<class T> template<class U> auto A<T>::g(U) -> decltype(ok(U{})) { return true; }\n\
         template<> template<class U> auto A<int>::g(U) -> decltype(ok(U{})) { return true; }\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    (
        "specialization_one_overload",
        "template<class T> struct A {\n\
         template<class U> static auto g(U) -> decltype(ok(U{})) { return true; }\n\
         template<class U> static auto g(U, int) -> decltype(ok(U{})) { return true; }\n\
         };\n\
         template<> template<class U> auto A<int>::g(U) -> decltype(ok(U{})) { return true; }\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "complete part=ReturnType[0] rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    (
        "specialization_of_partial",
        "template<class T, class V> struct A { template<class U> static auto g(U) -> decltype(ok(U{})) { return true; } };\n\
         template<class T> struct A<T, int> { template<class U> static auto g(U) -> decltype(ok(U{})) { return true; } };\n\
         template<> template<class U> auto A<char, int>::g(U) -> decltype(ok(U{})) { return true; }\n",
        "ok(U{}",
        &[
            "complete part=ReturnType[0] rows=0",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    (
        "specialization_nested",
        "template<class T> struct A { struct N { template<class U> static auto g(U) -> decltype(ok(U{})) { return true; } }; };\n\
         template<> template<class U> auto A<int>::N::g(U) -> decltype(ok(U{})) { return true; }\n",
        "ok(U{}",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    (
        "specialization_member_class_template",
        "template<class T> struct A {\n\
         template<class U, decltype(ok(U{})) V> struct M {};\n\
         template<class U, decltype(ok(U{})) V> struct Q {};\n\
         };\n\
         template<> template<class U, decltype(ok(U{})) V> struct A<int>::M { int i; };\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(spliced-pattern)) part=NttpType[1] rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    // The initializers do not have to match, so the member's stays complete.
    (
        "specialization_member_variable_template",
        "template<class T> struct A { template<class U> static constexpr decltype(ok(U{})) v = ok(U{}); };\n\
         template<> template<class U> constexpr decltype(ok(U{})) A<int>::v = !ok(U{});\n",
        "ok(U{}",
        &[
            "incomplete(open-group(no-region))",
            "complete part=VarInit[0] rows=0",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(member-var-template)) part=VarInit[0] rows=0",
        ],
    ),
    (
        "friend_abbreviated",
        "template<class T> struct A {\n\
         static auto g(auto u) -> decltype(ok(u)) { return true; }\n\
         static auto h(auto u) -> decltype(ok(u)) { return true; }\n\
         };\n\
         class B { template<class T> friend auto A<T>::g(auto u) -> decltype(ok(u)); };\n",
        "ok(u",
        &[
            "incomplete(open-group(no-region))",
            "complete part=ReturnType[0] rows=0",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    (
        "ok_explicit_class",
        "template<class T> struct A { template<class U> static auto g(U) -> decltype(ok(U{})) { return true; } };\n\
         template<> struct A<int> { template<class U> static auto g(U) -> decltype(ok(U{})); };\n\
         template<class U> auto A<int>::g(U) -> decltype(ok(U{})) { return true; }\n",
        "ok(U{}",
        &[
            "complete part=ReturnType[0] rows=0",
            "complete part=ReturnType[0] twins=#2 rows=0",
            "complete part=ReturnType[0] twins=#1 rows=0",
        ],
    ),
    (
        "specialization_keeps_the_class_head",
        "template<class T> requires (ok(T{})) struct A { template<class U> static typename U::x g(U); };\n\
         template<class T> requires (ok(T{})) template<class U> typename U::x A<T>::g(U) { return 1; }\n\
         template<> template<class U> typename U::x A<int>::g(U) { return 1; }\n",
        "ok(T{}",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
    (
        "ok_partials_member",
        "template<class T, class V> struct A;\n\
         template<class T> struct A<T, int> { static auto g(T) -> decltype(ok(T{})); };\n\
         template<class T> auto A<T, int>::g(T) -> decltype(ok(T{})) { return true; }\n",
        "ok(T{}",
        &[
            "complete part=ReturnType[0] twins=#1 rows=0",
            "complete part=ReturnType[0] twins=#0 rows=0",
        ],
    ),
    (
        "ok_member_class",
        "template<class T> struct A { template<class U> requires (ok(U{})) struct N; };\n\
         template<class T> template<class U> requires (ok(U{})) struct A<T>::N {};\n",
        "ok(U{}",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=Constraint[0] twins=#0 rows=0",
        ],
    ),
    (
        "ok_member_class_member",
        "template<class T> struct A { template<class U> struct N { auto g(U) -> decltype(ok(U{})); }; };\n\
         template<class T> template<class U> auto A<T>::N<U>::g(U) -> decltype(ok(U{})) { return true; }\n",
        "ok(U{}",
        &[
            "complete part=ReturnType[0] twins=#1 rows=0",
            "complete part=ReturnType[0] twins=#0 rows=0",
        ],
    ),
    (
        "ok_specialized_function",
        "template<class T> struct A { static auto g(T) -> decltype(ok(T{})) { return true; } };\n\
         template<> auto A<int>::g(int) -> decltype(ok(int{})) { return true; }\n",
        "ok(T{}",
        &["complete part=ReturnType[0] rows=1"],
    ),
    (
        "ok_explicit_instantiation",
        "template<class T> struct A { template<class U> static auto g(U) -> decltype(ok(U{})) { return true; } };\n\
         template auto A<int>::g(n::X) -> decltype(ok(n::X{}));\n",
        "ok(U{}",
        &["complete part=ReturnType[0] rows=1"],
    ),
    (
        "ok_deduction_guide",
        "template<class T> requires (ok(T{})) struct A { A(T) {} };\n\
         template<class T> requires (ok(T{})) A(T) -> A<T>;\n",
        "ok(T{}",
        &["complete part=Constraint[0] rows=0", "complete part=Constraint[0] rows=0"],
    ),
    (
        "ok_using_declaration",
        "template<class T> struct D { auto g(T) -> decltype(ok(T{})) { return true; } };\n\
         template<class T> struct A : D<T> { using D<T>::g; };\n",
        "ok(T{}",
        &["complete part=ReturnType[0] rows=0"],
    ),
    (
        "ok_override",
        "template<class T> struct D { virtual auto g(T) -> decltype(ok(T{})) { return true; } };\n\
         template<class T> struct A : D<T> { auto g(T) -> decltype(ok(T{})) override { return true; } };\n",
        "ok(T{}",
        &["complete part=ReturnType[0] rows=0", "complete part=ReturnType[0] rows=0"],
    ),
    (
        "friend_with_no_head_that_writes_an_expression",
        "template<class T> struct A { static auto g(T) -> decltype(ok(T{})) { return true; } };\n\
         template<class T> class B { friend auto A<T>::g(T) -> decltype(ok(T{})); };\n\
         B<n::X> b;\n",
        "ok(T{}",
        &["incomplete(open-group(no-region))", "incomplete(uncovered(friend-template-decl))"],
    ),
    (
        "ok_friend_not_of_a_nested_class",
        "template<class T> struct A { auto g(T) -> decltype(ok(T{})); };\n\
         template<class T> struct A<T*> { struct N { auto g(T) -> decltype(ok(T{})); }; };\n\
         class B { template<class T> friend auto A<T>::g(T) -> decltype(ok(T{})); };\n\
         B b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "complete part=ReturnType[0] rows=0",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // Two friends of one name: the second one alone reaches the nested class of
    // the partial specialization.
    (
        "friend_of_nested_class_in_a_partial",
        "template<class T> struct A { auto g(T) -> decltype(ok(T{})); struct N { auto g(T) -> decltype(ok(T{})); }; };\n\
         template<class T> struct A<T*> { struct N { auto g(T) -> decltype(ok(T{})); }; };\n\
         class B {\n\
         template<class T> friend auto A<T>::g(T) -> decltype(ok(T{}));\n\
         template<class T> friend auto A<T>::N::g(T) -> decltype(ok(T{}));\n\
         };\n\
         B b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // clang 19 rejects this friend and the one of `friend_constructor` as a
    // constraint that depends on an enclosing template parameter, a defect
    // clang 22 does not have (spec/landed/sema/WP-1130.md); kiln accepts them
    // at both levels.
    (
        "friend_constructor_and_a_partial",
        "template<class T> struct A { template<class U> requires (ok(U{})) A(U); };\n\
         template<class T> struct A<T*> { template<class U> requires (ok(U{})) A(U); };\n\
         class B { template<class T> template<class U> requires (ok(U{})) friend A<T>::A(U); };\n\
         B b;\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
];

/// [temp.friend]/5, [temp.expl.spec]/15, [temp.over.link]/6: a member whose
/// declaration is repeated where kiln keeps no pair is open.
#[test]
fn members_repeated_without_a_pair_are_open() {
    check_site_table("selection-coverage-repeated-members", REPEATED_MEMBERS);
}

/// Friends with a template head whose qualifier does not name the member's
/// written class (a namespace, an ordinary class, an instance, another name
/// for it, a parameter), members of abbreviated type, and what a friend leaves
/// alone. The columns are those of [`REPEATED_HEADS`]; a comment says what
/// becomes of the program when `n::ok` replaces `ok` at one place alone, with
/// `n::ok(int)` declared too.
const REPEATED_BY_FRIENDS: &[(&str, &str, &str, &[&str])] = &[
    // The friend is bound to the class; its qualifier names no class. Every
    // compiler rejects `n::ok` at any one place.
    (
        "friend_class_global",
        "template<class T> requires (ok(T{})) struct A { void m(); };\n\
         class B { template<class T> requires (ok(T{})) friend struct ::A; };\n\
         template<class T> requires (ok(T{})) void A<T>::m() {}\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "friend_class_in_a_namespace",
        "namespace q { template<class T> requires (ok(T{})) struct A { void m(); }; }\n\
         class B { template<class T> requires (ok(T{})) friend struct q::A; };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "friend_class_by_a_using_declaration",
        "namespace q { template<class T> requires (ok(T{})) struct A { void m(); }; }\n\
         using q::A;\n\
         class B { template<class T> requires (ok(T{})) friend struct ::A; };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "friend_class_of_a_class",
        "struct A { template<class U> requires (ok(U{})) struct N {}; };\n\
         class B { template<class U> requires (ok(U{})) friend struct A::N; };\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // g++ rejects the program as it is; every other compiler rejects `n::ok`
    // at any one place.
    (
        "friend_class_of_an_instance",
        "template<class T> struct A { template<class U, decltype(ok(U{})) V> struct N {}; };\n\
         class B { template<> template<class U, decltype(ok(U{})) V> friend struct A<int>::N; };\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) part=NttpType[1] rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "friend_class_of_the_enclosing_class",
        "struct O { template<class U> requires (ok(U{})) struct N {};\n\
         class B { template<class U> requires (ok(U{})) friend struct N; }; };\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "friend_class_type_constraint",
        "template<class T, class U> concept C = true;\n\
         template<class T, C<decltype(ok(T{}))> U> struct A { void m(); };\n\
         class B { template<class T, C<decltype(ok(T{}))> U> friend struct ::A; };\n\
         template<class T, C<decltype(ok(T{}))> U> void A<T, U>::m() {}\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "friend_class_in_a_class_template",
        "template<class T> requires (ok(T{})) struct A { void m(); };\n\
         template<class Z> class B { template<class T> requires (ok(T{})) friend struct ::A; };\n\
         template<class T> requires (ok(T{})) void A<T>::m() {}\n\
         B<int> b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) part=Members[0] rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    // A friend cannot declare a partial specialization ([temp.friend]/8), so
    // the ones of the class that it opens stay complete: every compiler rejects
    // `n::ok` at #1 or #2 alone and accepts it at both.
    (
        "friend_class_opens_no_partial",
        "template<class T> requires (ok(T{})) struct A {};\n\
         template<class T> requires (ok(T{}) && true) struct A<T*> { void m(); };\n\
         template<class T> requires (ok(T{}) && true) void A<T*>::m() {}\n\
         template<class V> class B { template<class T> requires (ok(T{})) friend struct ::A; };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "complete part=Constraint[0] twins=#2 rows=0",
            "complete part=EnclosingConstraint[0] twins=#1 rows=0",
            "incomplete(uncovered(friend-template-decl)) part=Members[0] rows=0",
        ],
    ),
    // A library's form ([istreambuf.iterator] and its `copy_n` helper): the two
    // declarations of `g` pair, the friend in the class template is a third
    // one. With `g(A<int>{}, 1)` called, every compiler rejects `n::ok` at any
    // one place and at #0 and #2 together; without a use none does.
    (
        "friend_function_unqualified_in_a_class_template",
        "template<class T> struct A;\n\
         template<class T> auto g(A<T>, T) -> decltype(ok(T{}));\n\
         template<class V> struct A { template<class T> friend auto g(A<T>, T) -> decltype(ok(T{})); };\n\
         template<class T> auto g(A<T>, T) -> decltype(ok(T{})) { return true; }\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // The friend is one of the declarations of `A`, which pair. Every compiler
    // rejects `n::ok` at any one place.
    (
        "ok_friend_class_unqualified",
        "template<class T> requires (ok(T{})) struct A { void m(); };\n\
         class B { template<class T> requires (ok(T{})) friend struct A; };\n\
         template<class T> requires (ok(T{})) void A<T>::m() {}\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1,#2 rows=0",
            "complete part=Constraint[0] twins=#0,#2 rows=0",
            "complete part=EnclosingConstraint[0] twins=#1,#0 rows=0",
        ],
    ),
    // Clang 19 rejects the program as it is; g++ alone rejects `n::ok` at #0
    // or #2; no compiler rejects `n::ok` at #1.
    (
        "abbreviated_head_clause",
        "template<class T> struct A {\n\
         template<class U> requires (ok(U{})) void g(U, auto) {}\n\
         template<class U> requires (ok(U{})) void h(U, auto) {}\n\
         };\n\
         class B { template<class T> template<class U> requires (ok(U{})) friend void A<T>::g(U, auto); };\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "complete part=Constraint[0] rows=0",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // g++ rejects the program as it is; no compiler rejects `n::ok` at any one
    // place.
    (
        "abbreviated_trailing_clause",
        "template<class T> struct A { void g(T, auto) requires (ok(T{})) {} };\n\
         class B { template<class T> friend void A<T>::g(T, auto) requires (ok(T{})); };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // Clang 19 rejects the program as it is; g++ alone rejects `n::ok` at any
    // one place.
    (
        "abbreviated_of_a_nested_class",
        "template<class T> struct A { struct N { template<class U> requires (ok(U{})) void g(U, auto) {} }; };\n\
         class B { template<class T> template<class U> requires (ok(U{})) friend void A<T>::N::g(U, auto); };\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "specialization_abbreviated",
        "template<class T> struct A { template<class U> requires (ok(U{})) void g(U, auto) {} };\n\
         template<> template<class U> requires (ok(U{})) void A<int>::g(U, auto) {}\n",
        "ok(U",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // A friend writes no default argument and no body. Clang 19 rejects the
    // program as it is; g++ alone rejects `n::ok` at #0 or #3; no compiler
    // rejects `n::ok` at #1 or #2.
    (
        "friend_leaves_what_it_does_not_repeat",
        "template<class T> struct A {\n\
         template<class U> requires (ok(U{})) void g(U, bool b = ok(U{})) { b = ok(U{}); }\n\
         };\n\
         class B { template<class T> template<class U> requires (ok(U{})) friend void A<T>::g(U, bool); };\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "complete part=FunctionDefault[0] rows=0",
            "complete part=Body[0] rows=0",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // `h` keeps its answer: the friend cannot name it. G++ rejects the program
    // as it is; every other compiler rejects `n::ok` at #0 or #3; no compiler
    // rejects `n::ok` at #1 or #2.
    (
        "friend_of_an_instance",
        "template<class T> struct A {\n\
         template<class U> requires (ok(U{})) void g(U) {}\n\
         template<class U> requires (ok(U{})) void g(U, int) {}\n\
         template<class U> requires (ok(U{})) void h(U) {}\n\
         };\n\
         class B { template<> template<class U> requires (ok(U{})) friend void A<int>::g(U); };\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=Constraint[0] rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    // g++ rejects the program as it is; every other compiler rejects `n::ok`
    // at any one place.
    (
        "friend_of_an_instance_by_a_type_name",
        "template<class T> struct A { template<class U> requires (ok(U{})) void g(U) {} };\n\
         using AI = A<int>;\n\
         class B { template<> template<class U> requires (ok(U{})) friend void AI::g(U); };\n",
        "ok(U",
        &["incomplete(open-group(no-region))", "incomplete(uncovered(friend-template-decl))"],
    ),
    // g++ rejects the program as it is; every other compiler rejects `n::ok`
    // at any one place.
    (
        "friend_of_an_instance_by_decltype",
        "template<class T> struct A { template<class U> requires (ok(U{})) void g(U) {} };\n\
         A<int> a;\n\
         class B { template<> template<class U> requires (ok(U{})) friend void decltype(a)::g(U); };\n",
        "ok(U",
        &["incomplete(open-group(no-region))", "incomplete(uncovered(friend-template-decl))"],
    ),
    // `Z` can be any class, so the friend is not bound and the unit is open.
    // G++ and kiln reject `n::ok` at #0 or #3; no compiler
    // rejects `n::ok` at #1 or #2.
    (
        "friend_of_a_parameter",
        "template<class T> struct A {\n\
         template<class U> requires (ok(U{})) void g(U) {}\n\
         template<class U> requires (ok(U{})) void h(U) {}\n\
         };\n\
         template<class U> struct D { auto g(U) -> decltype(ok(U{})); };\n\
         template<class Z> class B { template<class U> requires (ok(U{})) friend void Z::g(U); };\n\
         B<A<int>> b;\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl))",
        ],
    ),
    // g++ and kiln reject `n::ok` at any one place.
    (
        "friend_of_a_parameters_class",
        "template<class T> struct A { struct N { template<class U> requires (ok(U{})) void g(U) {} }; };\n\
         template<class Z> class B { template<class U> requires (ok(U{})) friend void Z::N::g(U); };\n\
         B<A<int>> b;\n",
        "ok(U",
        &["incomplete(open-group(no-region))", "incomplete(uncovered(friend-template-decl))"],
    ),
    // g++ rejects the program as it is; no compiler rejects `n::ok` at any one
    // place.
    (
        "friend_by_an_alias_template",
        "template<class T> requires (ok(T{})) struct A { void g(T) {} };\n\
         template<class T> using L = A<T>;\n\
         class B { template<class T> requires (ok(T{})) friend void L<T>::g(T); };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(uncovered(friend-template-decl))"],
    ),
    // A conversion function has no name to compare. G++ alone rejects `n::ok` at
    // any one place.
    (
        "friend_of_a_parameters_conversion",
        "template<class T> struct A { template<class U> requires (ok(U{})) operator U() { return U{}; } };\n\
         template<class Z> class B { template<class U> requires (ok(U{})) friend Z::operator U(); };\n\
         B<A<int>> b;\n",
        "ok(U",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) part=Members[0] rows=0",
        ],
    ),
    // The same without an instance. No compiler rejects `n::ok` at any one place.
    (
        "friend_of_a_parameter_without_an_instance",
        "template<class T> struct A { template<class U> requires (ok(U{})) void g(U) {} };\n\
         template<class Z> class B { template<class U> requires (ok(U{})) friend void Z::g(U); };\n",
        "ok(U",
        &["incomplete(open-group(no-region))", "incomplete(uncovered(friend-template-decl))"],
    ),
    // `S` names the class once more, so kiln takes the friend's head for the head
    // of the class. G++ rejects the program as it is; every other compiler rejects
    // `n::ok` at #0 or #2, kiln alone at #1.
    (
        "friend_by_a_member_type_name",
        "template<class T> requires (ok(T{})) struct A { void g(T); using S = A; };\n\
         class B { template<class T> requires (ok(T{})) friend void A<T>::S::g(T); };\n\
         template<class T> requires (ok(T{})) void A<T>::g(T) {}\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at #0 or #2; no compiler rejects it at #1.
    (
        "friend_by_a_member_type_name_in_a_class_template",
        "template<class T> requires (ok(T{})) struct A { void g(T); using S = A; };\n\
         template<class V> class B { template<class T> requires (ok(T{})) friend void A<T>::S::g(T); };\n\
         template<class T> requires (ok(T{})) void A<T>::g(T) {}\n\
         B<int> b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) part=Members[0] rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler but kiln rejects `n::ok` at any one place.
    (
        "friend_of_an_abbreviated_constructor",
        "struct A { A(auto a) requires (ok(a)) {} };\n\
         class B { friend A::A(auto a) requires (ok(a)); };\n",
        "ok(a",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // The friend is bound to `D<T>::g` and opens nothing of `A`. Every compiler
    // rejects `n::ok` at any one place.
    (
        "ok_bound_friend_of_another_class",
        "template<class T> requires (ok(T{})) struct A { void m(); };\n\
         template<class T> requires (ok(T{})) void A<T>::m() {}\n\
         template<class T> struct D { void g(T); };\n\
         class B { template<class T> friend void D<T>::g(T); };\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=EnclosingConstraint[0] twins=#0 rows=0",
        ],
    ),
    // The friend repeats a member template; the function `g` keeps its answer. G++
    // rejects the program as it is; no compiler rejects `n::ok`.
    (
        "friend_of_an_instance_leaves_other_kinds",
        "template<class T> struct A {\n\
         template<class U> void g(U) {}\n\
         auto g(T, int) -> decltype(ok(T{}));\n\
         };\n\
         class B { template<> template<class U> friend void A<int>::g(U); };\n",
        "ok(T",
        &["incomplete(uncovered(unsubstituted-part)) part=ReturnType[0] rows=1"],
    ),
    // Friends with no head of their own. Every compiler rejects `n::ok` at any one
    // place.
    (
        "friend_types_repeat_nothing",
        "template<class T> requires (ok(T{})) struct A { void m(); using X = T; void g(T); };\n\
         template<class T> requires (ok(T{})) void A<T>::m() {}\n\
         template<class V> class B { friend typename V::X; friend struct A<V>; friend void A<V>::g(V); };\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=EnclosingConstraint[0] twins=#0 rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "friend_type_name_of_a_class",
        "struct A { template<class U> requires (ok(U{})) void g(U) {} };\n\
         using S = A;\n\
         class B { template<class U> requires (ok(U{})) friend void S::g(U); };\n",
        "ok(U",
        &["incomplete(open-group(no-region))", "incomplete(uncovered(friend-template-decl))"],
    ),
    // G++ alone rejects `n::ok` at any one place.
    (
        "friend_class_by_an_alias_template_of_a_partial",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { struct N {}; };\n\
         template<class T> using L = A<T, P<T, decltype(ok(T{}))>>;\n\
         class B { template<class T> friend struct L<T>::N; };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(spliced-pattern)) part=AliasType[0] rows=0",
        ],
    ),
    // The friend's arguments are parameters, the alias template writes those of
    // the partial specialization. G++ alone rejects `n::ok` at any one place.
    (
        "friend_by_an_alias_template_of_a_partial",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { void f(T) {} };\n\
         template<class T> using L = A<T, P<T, decltype(ok(T{}))>>;\n\
         class B { template<class T> friend void L<T>::f(T); };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(spliced-pattern)) part=AliasType[0] rows=0",
        ],
    ),
];

/// Which friends kiln binds, and which open the whole unit. `W` is a class
/// template that no friend here repeats: its sites (#0 and #1) are `complete`
/// unless the unit is open. The columns and the comments are those of
/// [`REPEATED_BY_FRIENDS`].
const BOUND_AND_UNBOUND_FRIENDS: &[(&str, &str, &str, &[&str])] = &[
    // A type name that is a member of the friend's class and stands for an ordinary
    // class binds as the class's own name. Every compiler rejects `n::ok` at any one place.
    (
        "ok_type_name_of_a_class",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U, class V> struct N; };\n\
         class B { typedef S Z; template<class, class> friend struct Z::N; };\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=EnclosingConstraint[0] twins=#0 rows=0",
        ],
    ),
    // The form of a library (`promise<R>`): the type name is a member of a class
    // template and stands for an ordinary class through another type name. Every
    // compiler rejects `n::ok` at any one place.
    (
        "ok_type_name_of_a_class_in_a_class_template",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct M { template<class U, class V> struct N; };\n\
         struct G { using S = M; };\n\
         template<class R> class B { typedef G::S Z; template<class, class> friend struct Z::N; };\n\
         B<int> b;\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=EnclosingConstraint[0] twins=#0 rows=0",
        ],
    ),
    // Such a friend opens the member it is bound to, and nothing else. Every
    // compiler rejects `n::ok` at any one place.
    (
        "type_name_of_the_class_opens_the_member",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class T> requires (ok(T{})) struct N; };\n\
         class B { typedef S Z; template<class T> requires (ok(T{})) friend struct Z::N; };\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=EnclosingConstraint[0] twins=#0 rows=0",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // The type name stands for a class that takes `N` from another one. From here
    // on the friend is not bound, so that the whole unit is open. Every compiler
    // rejects `n::ok` at any one place.
    (
        "type_name_of_another_class",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U, class V> struct N; };\n\
         struct D : S { using S::N; };\n\
         class B { typedef D Z; template<class, class> friend struct Z::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // An instance. G++ rejects the program as it is; every other compiler rejects
    // `n::ok` at any one place.
    (
        "type_name_of_a_specialization",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct L { template<class U, class V> struct N; };\n\
         class B { typedef L<int> Z; template<> template<class, class> friend struct Z::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "type_name_of_an_explicit_specialization",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct L;\n\
         template<> struct L<int> { template<class U, class V> struct N; };\n\
         class B { typedef L<int> Z; template<class, class> friend struct Z::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "type_name_by_an_alias_template",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U, class V> struct N; };\n\
         template<class T> using K = S;\n\
         class B { template<class, class> friend struct K<int>::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "type_name_of_a_base_class",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U, class V> struct N; };\n\
         struct Q { typedef S Z; };\n\
         class B : Q { template<class, class> friend struct Z::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "type_name_by_a_using_declaration",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U, class V> struct N; };\n\
         struct Q { typedef S Z; };\n\
         class B : Q { using Q::Z; template<class, class> friend struct Z::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "type_name_in_an_inline_namespace",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U, class V> struct N; };\n\
         namespace q { typedef S Z; inline namespace i { typedef S Z; }\n\
         class B { template<class, class> friend struct Z::N; }; }\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "type_name_in_a_namespace",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U, class V> struct N; };\n\
         typedef S Z;\n\
         class B { template<class, class> friend struct Z::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // The injected class name of a template. Every compiler rejects `n::ok` at any one place.
    (
        "injected_name_of_a_class_template",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct A { template<class U, class V> struct N; template<class, class> friend struct A::N; };\n\
         A<int> a;\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "type_name_by_decltype",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U, class V> struct N; };\n\
         S s;\n\
         class B { template<class, class> friend struct decltype(s)::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // An ordinary class in an instance. G++ rejects the program as it is; every
    // other compiler rejects `n::ok` at any one place.
    (
        "type_name_of_a_class_in_a_class_template",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct O { struct I { template<class U, class V> struct N; }; };\n\
         class B { typedef O<int>::I Z; template<> template<class, class> friend struct Z::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "dependent_type_name",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         struct S { template<class U> void g(U) {} };\n\
         struct R0 { typedef S Z; };\n\
         template<class R> class B { typedef typename R::Z Z; template<class U> friend void Z::g(U); };\n\
         B<R0> b;\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // Clang and kiln warn that they ignore this friend; no compiler rejects
    // `n::ok` at any one place.
    (
        "ok_ignored_friend",
        "struct S { template<class U> requires (ok(U{})) struct N; };\n\
         struct R0 { typedef S Z; };\n\
         template<class R> class B { template<class U> requires (ok(U{})) friend struct R::Z::N; };\n\
         B<R0> b;\n",
        "ok(U",
        &[
            "complete part=Constraint[0] rows=0",
            "incomplete(uncovered(unsubstituted-part)) part=Members[0] rows=0",
        ],
    ),
    // A friend with no head whose type can hold a constraint. Every compiler
    // rejects `n::ok` at #0 or #1, g++ alone at #2.
    (
        "friend_with_no_head_placeholder",
        "template<class T, class U> concept C = true;\n\
         template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct A { C<decltype(ok(T{}))> auto g(T) { return 1; } };\n\
         template<class V> class B { friend C<decltype(ok(V{}))> auto A<V>::g(V); };\n\
         B<int> b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at #0 or #1, none at #2.
    (
        "friend_with_no_head_return_type",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct A { auto g(T) -> decltype(ok(T{})) { return true; } };\n\
         template<class V> class B { friend auto A<V>::g(V) -> decltype(ok(V{})); };\n\
         B<int> b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at #0 or #1, none at #2.
    (
        "friend_with_no_head_noexcept",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct A { void g(T) noexcept(ok(T{})) {} };\n\
         template<class V> class B { friend void A<V>::g(V) noexcept(ok(V{})); };\n\
         B<int> b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at #0 or #1, none at #2.
    (
        "friend_with_no_head_parameter",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct A { void g(decltype(ok(T{}))) {} };\n\
         template<class V> class B { friend void A<V>::g(decltype(ok(V{}))); };\n\
         B<int> b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at #0 or #1, none at #2.
    (
        "friend_with_no_head_partial",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T, class U> struct P {};\n\
         template<class T, class U> struct A {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { void g(T) {} };\n\
         template<class V> class B { friend void A<V, P<V, decltype(ok(V{}))>>::g(V); };\n\
         B<int> b;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Friends with no head, no clause and only plain types repeat nothing. Every
    // compiler rejects `n::ok` at any one place.
    (
        "ok_friend_with_no_head",
        "template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A { using X = T; struct S { void f(T); }; T* g(T&, P<T, int>) noexcept; X h(X); };\n\
         template<class V> class B { friend V* A<V>::g(V&, P<V, int>) noexcept; friend struct A<V>::S; friend void A<V>::S::f(V); friend typename A<V>::X A<V>::h(typename A<V>::X); };\n\
         class E { friend int* A<int>::g(int&, P<int, int>) noexcept; friend int A<int>::h(int); };\n\
         B<int> b;\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=EnclosingConstraint[0] twins=#0 rows=0",
        ],
    ),
    // `return_deduced`: after the call the type of `g` holds `int`.
    (
        "friend_with_no_head_deduced_before",
        "template<class T, class U> concept D = true;\n\
         template<class T> requires (ok(T{})) struct W { void m(); };\n\
         template<class T> requires (ok(T{})) void W<T>::m() {}\n\
         template<class T> struct A { D<decltype(ok(T{}))> auto g(T) { return 1; } };\n\
         typedef A<int> Z; int x = Z{}.g(1);\n\
         class B { friend D<decltype(ok(int{}))> auto Z::g(int); };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // The friend's qualifier names the primary template for the partial
    // specialization: its head is open too.
    (
        "friend_of_a_partial_with_a_constrained_head",
        "template<class T> struct A { void g(T); };\n\
         template<class T> requires (ok(T{})) struct A<T*> { void g(T*); };\n\
         template<class T> requires (ok(T{})) void A<T*>::g(T*) {}\n\
         class B { template<class T> requires (ok(T{})) friend void A<T*>::g(T*); };\n",
        "ok(T{})) ",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // The qualifier can hold an expression; the type of `g` cannot. That opens
    // the head of `A`.
    (
        "friend_with_no_head_expression_in_the_qualifier",
        "template<class T, class U> requires (ok(T{})) struct A { void g(int); };\n\
         template<class T, class U> requires (ok(T{})) void A<T, U>::g(int) {}\n\
         template<class V> class B { friend void A<int, decltype(ok(V{}))>::g(int); };\n\
         B<int> b;\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    (
        "friend_with_no_head_constant_in_the_qualifier",
        "template<class T, bool C> requires (ok(T{})) struct A { void g(int); };\n\
         template<class T, bool C> requires (ok(T{})) void A<T, C>::g(int) {}\n\
         template<class V> class B { friend void A<int, ok(V{})>::g(int); };\n\
         B<int> b;\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // The expression is in the qualifier of a template name.
    (
        "friend_with_no_head_template_name_in_the_qualifier",
        "template<class T> struct P { template<class U> struct Q {}; };\n\
         template<class T, template<class> class C> requires (ok(T{})) struct A { void g(int); };\n\
         template<class T, template<class> class C> requires (ok(T{})) void A<T, C>::g(int) {}\n\
         template<class V> class B { friend void A<int, P<decltype(ok(V{}))>::template Q>::g(int); };\n\
         B<int> b;\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
    // The same friends with plain arguments repeat nothing.
    (
        "ok_friend_with_no_head_plain_qualifier",
        "template<class T> struct P { template<class U> struct Q {}; };\n\
         template<class T, template<class> class C> requires (ok(T{})) struct A { void g(int); };\n\
         template<class T, template<class> class C> requires (ok(T{})) void A<T, C>::g(int) {}\n\
         template<class V> class B { friend void A<int, P<V>::template Q>::g(int); };\n\
         B<int> b;\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=2",
            "complete part=EnclosingConstraint[0] twins=#0 rows=2",
        ],
    ),
];

/// The arguments of a partial specialization that its members of every kind
/// repeat; the columns and the comments are those of [`REPEATED_BY_FRIENDS`].
const REPEATED_ARGUMENTS: &[(&str, &str, &str, &[&str])] = &[
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { struct N; };\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::N {};\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // g++ rejects the program as it is; every other compiler rejects `n::ok`
    // at any one place.
    (
        "args_member_enumeration",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { enum class E : int; };\n\
         template<class T> enum class A<T, P<T, decltype(ok(T{}))>>::E : int { e };\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_member_class_template",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { template<class V> struct N; };\n\
         template<class T> template<class V> struct A<T, P<T, decltype(ok(T{}))>>::N {};\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_member_of_a_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { struct N { void h(); }; };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::N::h() {}\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_member_partial_specialization",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { template<class V, class W> struct N; };\n\
         template<class T> template<class V> struct A<T, P<T, decltype(ok(T{}))>>::N<V, V*> {};\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_of_two_partial_specializations",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> {\n\
         template<class V, class W> struct M;\n\
         template<class V> struct M<V, P<V, decltype(ok(V{}))>> { void h(); struct Q; };\n\
         };\n\
         template<class T> template<class V> void A<T, P<T, decltype(ok(T{}))>>::M<V, P<V, decltype(ok(V{}))>>::h() {}\n\
         template<class T> template<class V> struct A<T, P<T, decltype(ok(T{}))>>::M<V, P<V, decltype(ok(V{}))>>::Q {};\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1,#2 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // The same program. Every compiler rejects `n::ok` at any one place.
    (
        "args_of_the_inner_partial_specialization",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> {\n\
         template<class V, class W> struct M;\n\
         template<class V> struct M<V, P<V, decltype(ok(V{}))>> { void h(); struct Q; };\n\
         };\n\
         template<class T> template<class V> void A<T, P<T, decltype(ok(T{}))>>::M<V, P<V, decltype(ok(V{}))>>::h() {}\n\
         template<class T> template<class V> struct A<T, P<T, decltype(ok(T{}))>>::M<V, P<V, decltype(ok(V{}))>>::Q {};\n",
        "ok(V",
        &[
            "complete part=Args[0] twins=#1,#2 rows=0",
            "complete part=Args[0] twins=#0,#2 rows=0",
            "complete part=EnclosingArgs[1] twins=#0,#1 rows=0",
        ],
    ),
    // The function's own arguments are `Args`; the two kinds name each other.
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_function_and_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { struct N; void m(); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::m() {}\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::N {};\n\
         A<int, P<int, bool>>::N an;\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1,#2 rows=1",
            "complete part=Args[0] twins=#0,#2 rows=1",
            "complete part=EnclosingArgs[0] twins=#0,#1 rows=1",
        ],
    ),
    // g++ alone rejects `n::ok` at any one place.
    (
        "args_repeated_by_a_friend",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { void g(T) {} };\n\
         class B { template<class T> friend void A<T, P<T, decltype(ok(T{}))>>::g(T); };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(friend-template-decl)) rows=0",
        ],
    ),
    // g++ alone rejects `n::ok` at any one place.
    (
        "args_repeated_by_a_friend_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { struct N {}; };\n\
         class B { template<class T> friend struct A<T, P<T, decltype(ok(T{}))>>::N; };\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(uncovered(friend-template-decl))"],
    ),
    // The friend's arguments are its parameters, or those of another partial
    // specialization. No compiler rejects `n::ok` at #0.
    (
        "ok_args_friend_of_the_primary",
        "template<class T, class U> struct A { void g(T) {} };\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { void g(T) {} };\n\
         template<class T> struct A<T, P<T, void>> { void g(T) {} };\n\
         class B {\n\
         template<class T, class U> friend void A<T, U>::g(T);\n\
         template<class T> friend void A<T, P<T, void>>::g(T);\n\
         };\n",
        "ok(T",
        &["complete part=Args[0] rows=0"],
    ),
    // The definition's own type writes the partial specialization again (#1).
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_in_the_return_type",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = int; type f(); };\n\
         template<class T> typename A<T, P<T, decltype(ok(T{}))>>::type A<T, P<T, decltype(ok(T{}))>>::f() { return 0; }\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(shape))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // The same for a member of a member class, whose arguments are
    // `EnclosingArgs`. Every compiler rejects `n::ok` at any one place.
    (
        "args_in_the_return_type_of_a_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { struct It { It& operator++(); }; };\n\
         template<class T> typename A<T, P<T, decltype(ok(T{}))>>::It& A<T, P<T, decltype(ok(T{}))>>::It::operator++() { return *this; }\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(shape))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_in_a_parameter_type",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = int; void f(type); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::f(typename A<T, P<T, decltype(ok(T{}))>>::type) {}\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(shape))",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_in_a_variable_type",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = int; static type v; };\n\
         template<class T> typename A<T, P<T, decltype(ok(T{}))>>::type A<T, P<T, decltype(ok(T{}))>>::v = 0;\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(shape))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // The declaration in the class writes the arguments, its definition the
    // injected name. Every compiler rejects `n::ok` at any one place.
    (
        "args_in_the_type_in_the_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { void f(A<T, P<T, decltype(ok(T{}))>>); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::f(A) {}\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(shape))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Every compiler rejects `n::ok` at any one place.
    (
        "args_by_an_alias_template",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> using L = A<T, P<T, decltype(ok(T{}))>>;\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { void f(A&); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::f(L<T>&) {}\n",
        "ok(T",
        &[
            "incomplete(uncovered(spliced-pattern)) part=AliasType[0] rows=0",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // Clang rejects the program as it is; every other compiler rejects `n::ok` at
    // any one place.
    (
        "args_by_a_default_argument",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T, class U = A<T, P<T, decltype(ok(T{}))>>> struct D {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { void f(D<T, A>); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::f(D<T>) {}\n",
        "ok(T",
        &[
            "incomplete(uncovered(spliced-pattern)) part=DefaultArg[0] rows=0",
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
        ],
    ),
    // The injected name, a member type and a parameter do not write the arguments;
    // neither do a trailing return type with the injected name and an initializer.
    // Every compiler rejects `n::ok` at any one place.
    (
        "ok_args_plain_types",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; void f(A&, T, type); A& g(); static T v; };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::f(A&, T, type) {}\n\
         template<class T> auto A<T, P<T, decltype(ok(T{}))>>::g() -> A& { return *this; }\n\
         template<class T> T A<T, P<T, decltype(ok(T{}))>>::v = T{};\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1,#2,#3 rows=0",
            "complete part=Args[0] twins=#0,#2,#3 rows=0",
            "complete part=Args[0] twins=#0,#1,#3 rows=0",
            "complete part=Args[0] twins=#0,#1,#2 rows=0",
        ],
    ),
    // Every compiler rejects `n::ok` at #0 or #1, none at #2.
    (
        "args_in_a_body",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = int; void f(type); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::f(type) { A<T, P<T, decltype(ok(T{}))>> x; }\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=Body[0] rows=0",
        ],
    ),
    // A member class template with a head of its own beside the arguments. Every
    // compiler rejects `n::ok` at any one place.
    (
        "args_member_class_template_with_a_head",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { template<class V, P<V, decltype(ok(V{}))>* W> struct Q; };\n\
         template<class T> template<class V, P<V, decltype(ok(V{}))>* W> struct A<T, P<T, decltype(ok(T{}))>>::Q {};\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // A body can name the partial specialization, which it does only while the
    // arguments are the same. g++ and clang reject these rows, up to the alias, if
    // `n::ok` is written at the class and at the member's qualifier alone.
    (
        "args_in_the_body_of_a_nested_member",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct N { static int v; N(); void g(int = 0); T t; }; void f(); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::N::g(int) { A<T, P<T, decltype(ok(T{}))>>::type x{}; }\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=Body[0] rows=0",
        ],
    ),
    // Also in a lambda or a local class of the body.
    (
        "args_in_a_lambda_in_a_body",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct N { static int v; N(); void g(int = 0); T t; }; void f(); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::N::g(int) { auto l = [] { A<T, P<T, decltype(ok(T{}))>>::type x{}; }; }\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=Body[0] rows=0",
        ],
    ),
    (
        "args_in_a_mem_initializer",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct N { static int v; N(); void g(int = 0); T t; }; void f(); };\n\
         template<class T> A<T, P<T, decltype(ok(T{}))>>::N::N() : t(A<T, P<T, decltype(ok(T{}))>>::type{}) {}\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=Body[0] rows=0",
        ],
    ),
    (
        "args_in_an_initializer",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct N { static int v; N(); void g(int = 0); T t; }; void f(); };\n\
         template<class T> int A<T, P<T, decltype(ok(T{}))>>::N::v = A<T, P<T, decltype(ok(T{}))>>::type{};\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=VarInit[0] rows=0",
        ],
    ),
    (
        "args_in_a_default_argument",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct R; };\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::R { void z(int = A<T, P<T, decltype(ok(T{}))>>::type{}) {} };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=FunctionDefault[0] rows=0",
        ],
    ),
    (
        "args_in_the_bases_of_a_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct D {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct R; };\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::R : D<A<T, P<T, decltype(ok(T{}))>>::type> {};\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=BaseClause[0] rows=0",
        ],
    ),
    // Whatever a member class defined outside holds is written once, too.
    (
        "args_in_a_member_of_a_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct R; };\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::R { int x = A<T, P<T, decltype(ok(T{}))>>::type{}; };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete rows=0",
        ],
    ),
    (
        "args_in_a_body_in_a_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct R; };\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::R { template<class W> void z(W) { A<T, P<T, decltype(ok(T{}))>>::type x; } };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=Body[0] rows=0",
        ],
    ),
    (
        "args_in_a_parameter_in_a_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct R; };\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::R { void z(decltype(A<T, P<T, decltype(ok(T{}))>>::type{})); };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=ParamType[0] rows=0",
        ],
    ),
    (
        "args_in_a_nested_class_in_a_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct R; };\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::R { struct RR { int x = A<T, P<T, decltype(ok(T{}))>>::type{}; }; };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete rows=0",
        ],
    ),
    // A friend defined there is a function of the namespace.
    (
        "args_in_a_friend_in_a_member_class",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct R; };\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>>::R { friend void k(T) { A<T, P<T, decltype(ok(T{}))>>::type x; } };\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(open-group(no-region))",
            "complete part=Body[0] rows=0",
        ],
    ),
    // The alias template writes them; the body names the alias.
    (
        "args_in_a_body_by_an_alias",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct N { static int v; N(); void g(int = 0); T t; }; void f(); };\n\
         template<class T> using L = A<T, P<T, decltype(ok(T{}))>>;\n\
         template<class T> using M = L<T>;\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::N::g(int) { M<T>::type x{}; }\n",
        "ok(T",
        &[
            "incomplete(open-group(no-region))",
            "incomplete(uncovered(spliced-pattern)) part=AliasType[0] rows=0",
            "incomplete(open-group(no-region))",
        ],
    ),
    // A dependent member name is never the current instantiation: every compiler
    // accepts `n::ok` at #0 and #2.
    (
        "ok_args_behind_a_dependent_name_in_a_body",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct N { void g(int); }; };\n\
         template<class T> struct ty { using t = A<T, P<T, decltype(ok(T{}))>>; };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::N::g(int) { typename ty<T>::t::type x{}; }\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#2 rows=0",
            "complete part=Members[0] rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // The injected name repeats no arguments. Every compiler accepts `n::ok` at
    // #0 and #1.
    (
        "ok_args_injected_name_in_a_body",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct N { static int v; N(); void g(int = 0); T t; }; void f(); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::N::g(int) { A::type x{}; T y{}; }\n",
        "ok(T",
        &[
            "complete part=Args[0] twins=#1 rows=0",
            "complete part=EnclosingArgs[0] twins=#0 rows=0",
        ],
    ),
    // Any name of the template counts, whatever its arguments are.
    (
        "args_of_another_specialization_in_a_body",
        "template<class T, class U> struct A {};\n\
         template<class T, class U> struct P {};\n\
         template<class T> struct A<T, P<T, decltype(ok(T{}))>> { using type = T; struct N { static int v; N(); void g(int = 0); T t; }; void f(); };\n\
         template<class T> void A<T, P<T, decltype(ok(T{}))>>::N::g(int) { A<int, int> x; }\n",
        "ok(T",
        &["incomplete(open-group(no-region))", "incomplete(open-group(no-region))"],
    ),
];

/// The alias template of a header that was read without keys has no record of
/// the names behind it. It can lead to the template, so the arguments of the
/// partial specialization are open.
#[test]
fn an_alias_without_a_record_opens_the_arguments_it_can_repeat() {
    let dir = scratch("selection-coverage-args-unrecorded-alias");
    let header = format!(
        "{REPEATED_HEAD}template<class T, class U> struct A {{}};\n\
         template<class T, class U> struct P {{}};\n\
         template<class T> using L = A<T, P<T, decltype(ok(T{{}}))>>;\n"
    );
    let source = "template<class T> struct A<T, P<T, decltype(ok(T{}))>> { void f(L<T>&); };\n\
        template<class T> void A<T, P<T, decltype(ok(T{}))>>::f(A&) {}\n";
    std::fs::write(dir.join("a.hpp"), &header).unwrap();
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // The verifier would record the names.
        let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .current_dir(&dir)
            .env_remove("KILN_VERIFY_WRITTEN_REFS")
            .args(["-std=c++20", compat, "-x", "c++-header", "a.hpp", "-o", "a.pch"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let options =
            ["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-selection-coverage"];
        let out = kiln(&dir, &[&options[..], &[compat, "-include-pch", "a.pch", "a.cpp"]].concat());
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for site in ["1:45", "2:43"] {
            assert_eq!(section(&dump, site), ["incomplete(open-group(no-region))"], "{dump}");
        }
    }
}

/// A friend is bound by its qualifier and its name; which friends count as
/// bound, and that every other one opens the unit.
#[test]
fn a_friend_that_is_not_bound_opens_the_unit() {
    check_site_table("selection-coverage-unbound-friends", BOUND_AND_UNBOUND_FRIENDS);
}

/// The head of a friend whose qualifier is a type name is compared with the
/// member's: with another number of parameters the unit has an error, and no
/// site is complete.
#[test]
fn a_type_name_does_not_hide_a_wrong_head() {
    let dir = scratch("selection-coverage-type-name-wrong-head");
    let source = "constexpr bool ok(int) { return true; }\n\
        template<class T> requires (ok(T{})) struct W { void m(); };\n\
        struct S { template<class U, class V> struct N; };\n\
        class B { typedef S Z; template<class> friend struct Z::N; };\n";
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let keys = "-fkiln-written-ref-keys";
        let out =
            kiln(&dir, &[compat, "-fsyntax-only", keys, "-fkiln-dump-selection-coverage", "a.cpp"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("too few template parameters in template redeclaration"),
            "{stderr}"
        );
        let dump = String::from_utf8(out.stdout).unwrap();
        assert_eq!(section(&dump, "2:29"), ["incomplete(unit-errors)"], "{dump}");
    }
}

/// [temp.friend]/1, [temp.friend]/5: the friend is one more declaration of the
/// template it is bound to, whatever its qualifier is.
#[test]
fn friends_with_any_qualifier_open_what_they_repeat() {
    check_site_table("selection-coverage-repeated-by-friends", REPEATED_BY_FRIENDS);
}

/// [temp.mem]/1: the site in the partial specialization's arguments names each
/// copy, whatever the member is. ([`kiln`] runs the check of the table, which
/// stops at a site without a part.)
#[test]
fn repeated_partial_arguments_pair() {
    check_site_table("selection-coverage-repeated-arguments", REPEATED_ARGUMENTS);
}

/// Two specialized members of one name whose position no known member has: an
/// interface built without keys has no part of `A`'s overloads, so the overload
/// that the unit defines is opened by its name. The answer reports the
/// specialization that is declared first, whatever the order of the table it
/// is read from.
#[test]
fn open_member_reports_the_first_specialization() {
    use kiln_ast::written_refs::{CoverageGap, OpenWhy, REF_DEPENDENT, SelectionCoverage};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("selection-coverage-first-specialization");
    let others = ["U", "U, char", "U, int", "U, long", "U, short", "U, float"];
    let members: String = others
        .iter()
        .map(|p| format!("template<class U> void g({p}) {{}}\n"))
        .collect::<Vec<_>>()
        .concat();
    let interface = format!(
        "export module a;\nconstexpr bool ok(int) {{ return true; }}\n\
         template<class T> struct A {{\n{members}\
         template<class U> requires (ok(U{{}})) void g(U, int, int);\n}};\n"
    );
    std::fs::write(dir.join("a.cppm"), interface).unwrap();
    let mut backward = others;
    backward.reverse();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let bmi =
            kiln(&dir, &[compat, "-fkiln-bmi-image", "--precompile", "a.cppm", "-o", "a.pcm"]);
        assert!(bmi.status.success(), "{}", String::from_utf8_lossy(&bmi.stderr));
        for (order, params) in [("forward", others), ("backward", backward)] {
            let specialized: String = params
                .iter()
                .map(|p| format!("template<> template<class U> void A<int>::g({p}) {{}}\n"))
                .collect::<Vec<_>>()
                .concat();
            let source = format!(
                "module a;\n{specialized}\
                 template<class T> template<class U> requires (ok(U{{}}))\n\
                 void A<T>::g(U, int, int) {{}}\n"
            );
            let path = dir.join("unit.cpp");
            std::fs::write(&path, source).unwrap();
            let bmi = format!("-fmodule-file=a={}", dir.join("a.pcm").display());
            let args = [
                "-std=c++20",
                "-fsyntax-only",
                compat,
                "-fkiln-bmi-image",
                &bmi,
                path.to_str().unwrap(),
            ]
            .map(str::to_owned);
            let mut options = FrontEndOptions::default();
            options.written_refs = true;
            options.written_ref_keys = true;
            let out = run_front_end("kiln++", &args, options, |fe| {
                let ast = fe.ast;
                let refs = &ast.written_refs;
                let ix = refs.selection_coverage_index(ast, fe.sm);
                // The first one is the interface's own.
                let site = refs
                    .iter()
                    .filter(|(_, row)| {
                        row.flags & REF_DEPENDENT != 0 && fe.sm.span_text(row.range) == Some("ok")
                    })
                    .last()
                    .expect("the clause of the definition")
                    .0;
                let answer = refs.selection_coverage(ast, &ix, site);
                let SelectionCoverage::Incomplete(CoverageGap::OpenGroup { decl, why }) = answer
                else {
                    panic!("{compat} {order}: {answer:?}");
                };
                assert_eq!(why, OpenWhy::NoRegion);
                let line = fe.sm.line_col(ast.decls.get(decl).loc()).unwrap().line;
                assert_eq!(line, 2, "{compat} {order}");
            })
            .unwrap();
            assert!(out.value.is_some(), "{out:?}");
        }
    }
}

/// What an edit of the member alone does, the reason for the open answer:
/// name, and whether clang 22, clang 19 and kiln reject the program in which
/// only the member's site names `n::ok`. g++ 13 and 16 reject each of them
/// except `friend_member_class`, and g++ 13 accepts
/// `specialization_member_class_template`; the rows of the two later tables
/// say it themselves. clang 19 rejects `abbreviated_head_clause` with no edit.
#[test]
fn an_edit_of_the_repeated_member_alone() {
    let dir = scratch("selection-coverage-repeated-members-edit");
    let head = REPEATED_HEAD.replace(
        "{ return true; } }",
        "{ return true; } constexpr bool ok(int) { return true; } }",
    );
    for (name, rejects) in [
        ("friend_function", [false, false, false]),
        ("friend_of_nested_class", [false, false, false]),
        ("friend_one_overload", [false, false, false]),
        ("friend_member_class", [true, true, true]),
        ("specialization", [true, true, true]),
        ("specialization_clause", [true, true, true]),
        ("specialization_one_overload", [true, true, true]),
        ("specialization_nested", [true, true, true]),
        ("specialization_member_class_template", [true, true, true]),
        ("friend_class_global", [true, true, true]),
        ("friend_class_in_a_namespace", [true, true, true]),
        ("friend_class_by_a_using_declaration", [true, true, true]),
        ("friend_class_of_a_class", [true, true, true]),
        ("friend_class_of_an_instance", [true, true, true]),
        ("friend_class_of_the_enclosing_class", [true, true, true]),
        ("friend_class_type_constraint", [true, true, true]),
        ("friend_class_in_a_class_template", [true, true, true]),
        ("abbreviated_head_clause", [false, true, false]),
        ("specialization_abbreviated", [true, true, true]),
        ("friend_of_an_instance", [true, true, true]),
        ("friend_of_an_instance_by_a_type_name", [true, true, true]),
        ("friend_of_an_instance_by_decltype", [true, true, true]),
        ("friend_of_a_parameter", [false, false, true]),
        ("friend_of_a_parameters_class", [false, false, true]),
        ("args_member_class", [true, true, true]),
        ("args_member_enumeration", [true, true, true]),
        ("args_member_class_template", [true, true, true]),
        ("args_member_of_a_member_class", [true, true, true]),
        ("args_member_partial_specialization", [true, true, true]),
        ("args_of_two_partial_specializations", [true, true, true]),
        ("args_function_and_class", [true, true, true]),
        ("args_repeated_by_a_friend", [false, false, false]),
    ] {
        let &(_, text, ..) = [REPEATED_MEMBERS, REPEATED_BY_FRIENDS, REPEATED_ARGUMENTS]
            .into_iter()
            .flatten()
            .find(|row| row.0 == name)
            .unwrap();
        let file = format!("{name}.cpp");
        std::fs::write(dir.join(&file), format!("{head}{}", text.replacen("ok(", "n::ok(", 1)))
            .unwrap();
        for (clang, reject) in [("clang++-22", rejects[0]), ("clang++-19", rejects[1])] {
            match Command::new(clang)
                .current_dir(&dir)
                .args(["-std=c++20", "-fsyntax-only", &file])
                .output()
            {
                Ok(out) => assert_eq!(!out.status.success(), reject, "{clang} {name}"),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => panic!("{clang}: {err}"),
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let out = kiln(&dir, &[compat, "-fsyntax-only", &file]);
            assert_eq!(!out.status.success(), rejects[2], "{compat} {name}");
        }
    }
}

/// The declaration that repeats the member is read after a PCH or a module
/// with the class was, or comes with them.
#[test]
fn prefix_and_module_open_repeated_members() {
    let dir = scratch("selection-coverage-repeated-members-carry");
    let class = "struct X { using x = int; };\n\
        template<class T> struct A {\n\
          template<class U> static typename U::x g(U);\n\
          template<class U> static typename U::x h(U);\n\
          template<class U> static typename U::x s(U);\n\
        };\n";
    let again = "class B { template<class T> template<class U> friend typename U::x A<T>::g(U); };\n\
        template<> template<class U> typename U::x A<int>::s(U) { return 1; }\n";
    std::fs::write(dir.join("class.hpp"), class).unwrap();
    std::fs::write(dir.join("both.hpp"), format!("{class}{again}")).unwrap();
    std::fs::write(dir.join("again.cpp"), again).unwrap();
    std::fs::write(dir.join("empty.cpp"), "").unwrap();
    std::fs::write(dir.join("image.cppm"), format!("export module image;\nexport {{\n{class}}}\n"))
        .unwrap();
    std::fs::write(
        dir.join("lib.cppm"),
        format!("export module lib;\nexport {{\n{class}}}\n{again}"),
    )
    .unwrap();
    std::fs::write(dir.join("import_image.cpp"), format!("import image;\n{again}")).unwrap();
    std::fs::write(dir.join("import_lib.cpp"), "import lib;\n").unwrap();
    let coverage = |args: &[&str]| {
        let mut all = vec!["-fsyntax-only", "-v", "-fkiln-dump-selection-coverage"];
        all.extend_from_slice(args);
        let out = kiln(&dir, &all);
        let diagnostic = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {diagnostic}");
        (String::from_utf8(out.stdout).unwrap(), diagnostic)
    };
    let check = |what: &str, dump: &str, line: u32, open: &str, complete: &str| {
        for (nth, want) in [open, complete, open].into_iter().enumerate() {
            let site = format!("{}:38", line + u32::try_from(nth).unwrap());
            let rows: Vec<&str> = dump
                .lines()
                .filter(|l| l.starts_with("coverage  ") && l.contains(&format!("{site}  ")))
                .collect();
            let [row] = rows[..] else { panic!("{what} {site}: {rows:?}\n{dump}") };
            assert!(row.contains(want), "{what} {site}: {row}\n{dump}");
        }
    };
    let open = "  incomplete(open-group(no-region))";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let keys = "-fkiln-written-ref-keys";
        for (header, main) in [("class.hpp", "again.cpp"), ("both.hpp", "empty.cpp")] {
            let out = kiln(&dir, &[compat, keys, "-x", "c++-header", header, "-o", "p.pch"]);
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            let (dump, why) = coverage(&[compat, "-include-pch", "p.pch", main]);
            assert!(why.contains("matches; restoring it"), "{why}");
            check(header, &dump, 3, open, "  complete part=ReturnType[0]");
        }
        for (module, line, by_image) in [("image", 5, true), ("lib", 5, false)] {
            let image = [compat, keys, "-fkiln-bmi-image"];
            let (source, file) = (format!("{module}.cppm"), format!("{module}.pcm"));
            let mut build = image.to_vec();
            build.extend(["--precompile", "-x", "c++-module", &source, "-o", &file]);
            let out = kiln(&dir, &build);
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            let of_module = format!("-fmodule-file={module}={file}");
            let use_ = format!("import_{module}.cpp");
            let mut read = image.to_vec();
            read.extend([of_module.as_str(), &use_]);
            let (dump, why) = coverage(&read);
            assert_eq!(why.contains("from its declaration image"), by_image, "{why}");
            let complete = if by_image {
                "  incomplete(uncovered(module-image-pattern)) part=ReturnType[0]"
            } else {
                "  complete part=ReturnType[0]"
            };
            check(module, &dump, line, open, complete);
        }
    }
}

/// A declaration image does not carry the form of the friend `A<W>::M`, so
/// the friend is not bound and may repeat any class or function: the unit is
/// open. Read from its text it repeats nothing.
#[test]
fn an_image_opens_the_unit_if_a_friend_is_not_carried() {
    let dir = scratch("selection-coverage-friend-not-carried");
    let decls = |export: &str| {
        format!(
            "{export}struct X {{ using x = int; }};\n\
             {export}template<class T> struct A {{\n\
             template<class U> static typename U::x g(U);\n\
             struct M {{\n\
             template<class U> static typename U::x h(U);\n\
             }}; }};\n\
             {export}template<class T> struct O {{ struct M {{}};\n\
             template<class U> static typename U::x g(U);\n\
             }};\n\
             {export}template<class W> class B {{ friend struct A<W>::M; }};\n"
        )
    };
    std::fs::write(dir.join("m.cppm"), format!("export module m;\n{}", decls("export "))).unwrap();
    std::fs::write(dir.join("import.cpp"), "import m;\n").unwrap();
    std::fs::write(dir.join("text.cpp"), format!("\n{}", decls(""))).unwrap();
    let text = "complete part=ReturnType[0] rows=0";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let options =
            [compat, "-v", "-fkiln-written-ref-keys", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm"];
        let run = |args: &[&str]| {
            let out = kiln(&dir, &[&options[..], args].concat());
            let diagnostic = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{compat} {args:?}: {diagnostic}");
            (String::from_utf8(out.stdout).unwrap(), diagnostic)
        };
        run(&["--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"]);
        let dump = ["-fsyntax-only", "-fkiln-dump-selection-coverage"];
        let (imported, why) = run(&[&dump[..], &["import.cpp"]].concat());
        assert!(why.contains("from its declaration image"), "{why}");
        let (textual, _) = run(&[&dump[..], &["text.cpp"]].concat());
        let want = "incomplete(open-group(no-region))";
        for site in ["4:38", "6:38", "9:38"] {
            assert_eq!(
                section(&imported, &format!("m.cppm:{site}")),
                [want],
                "{compat} {imported}"
            );
            assert_eq!(section(&textual, site), [text], "{compat} {textual}");
        }
    }
}

/// A constraint of an abbreviated function template with two declarations
/// ([dcl.fct]/22); the columns are those of [`REPEATED_HEADS`].
const ABBREVIATED: &[(&str, &str, &str, &[&str])] = &[
    (
        "trailing",
        "void k(auto a) requires (ok(decltype(a){}));\n\
         void k(auto a) requires (ok(decltype(a){})) {}\n",
        "ok(decltype",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=Constraint[0] twins=#0 rows=0",
        ],
    ),
    (
        "written_head",
        "template<class T> requires (ok(T{})) void k(T, auto);\n\
         template<class T> requires (ok(T{})) void k(T, auto) {}\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=Constraint[0] twins=#0 rows=0",
        ],
    ),
    (
        "trailing_after_a_written_head",
        "template<class T> requires (ok(T{})) void k(T, auto) requires (ok(T{}));\n\
         template<class T> requires (ok(T{})) void k(T, auto) requires (ok(T{})) {}\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#2 rows=0",
            "complete part=Constraint[0] twins=#3 rows=0",
            "complete part=Constraint[0] twins=#0 rows=0",
            "complete part=Constraint[0] twins=#1 rows=0",
        ],
    ),
    (
        "member_of_a_class_template",
        "template<class T> struct G { void k(auto) requires (ok(T{})); };\n\
         template<class T> void G<T>::k(auto) requires (ok(T{})) {}\n",
        "ok(T",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=Constraint[0] twins=#0 rows=0",
        ],
    ),
    // The clause is substituted but not judged (WP-6101), so its key's account
    // is never whole. With a written head these sites are `complete`.
    (
        "used",
        "void k(auto a) requires (ok(decltype(a){}));\n\
         void k(auto a) requires (ok(decltype(a){})) {}\n\
         void use() { k(n::X{}); }\n",
        "ok(decltype",
        &[
            "incomplete(key-account) part=Constraint[0] twins=#1 rows=2",
            "incomplete(key-account) part=Constraint[0] twins=#0 rows=2",
        ],
    ),
    // The same without a specialization.
    (
        "not_satisfied",
        "void k(auto a) requires (!ok(decltype(a){}));\n\
         void k(auto a) requires (!ok(decltype(a){})) {}\n\
         void k(...);\n\
         void use() { k(n::X{}); }\n",
        "ok(decltype",
        &[
            "incomplete(key-account) part=Constraint[0] twins=#1 rows=2",
            "incomplete(key-account) part=Constraint[0] twins=#0 rows=2",
        ],
    ),
    // A written head and an abbreviated one pair.
    (
        "other_declaration_not_abbreviated",
        "template<class T> void k(T a) requires (ok(decltype(a){}));\n\
         void k(auto a) requires (ok(decltype(a){})) {}\n",
        "ok(decltype",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=Constraint[0] twins=#0 rows=0",
        ],
    ),
    // One canonical constraint, two written names: no pair.
    (
        "different_names",
        "template<class> using Void = void;\n\
         template<class> constexpr bool C = true;\n\
         template<class T> void k(T, auto) requires C<Void<typename T::wa>>;\n\
         template<class T> void k(T, auto) requires C<Void<typename T::wb>> {}\n",
        "w",
        &["incomplete(open-group(not-equivalent))", "incomplete(open-group(not-equivalent))"],
    ),
    (
        "requires_expression",
        "void k(auto a) requires requires { ok(decltype(a){}); };\n\
         void k(auto a) requires requires { ok(decltype(a){}); } {}\n",
        "ok(decltype",
        &[
            "complete part=Constraint[0] twins=#1 rows=0",
            "complete part=Constraint[0] twins=#0 rows=0",
        ],
    ),
    // One declaration, unused and used.
    (
        "one_declaration",
        "void k(auto a) requires (ok(decltype(a){})) {}\n\
         template<class T> struct G { void k(auto) requires (ok(decltype(T{}){})) {} };\n\
         void use() { G<int>{}.k(1); }\n",
        "ok(decltype",
        &[
            "complete part=Constraint[0] rows=0",
            "incomplete(key-account) part=Constraint[0] rows=2",
        ],
    ),
];

/// [dcl.fct]/22: the declarations of an abbreviated function template pair by
/// their constraints. A site is `complete` only as long as no key substituted
/// it: such a clause is not judged (WP-6101).
#[test]
fn constraints_of_abbreviated_templates_pair_and_stay_open_when_used() {
    check_site_table("selection-coverage-abbreviated", ABBREVIATED);
}

/// The first declaration comes from a prefix or a module.
#[test]
fn prefix_and_module_carry_abbreviated_constraints() {
    let dir = scratch("selection-coverage-abbreviated-carry");
    let free = format!("{REPEATED_HEAD}void k(auto a) requires (ok(decltype(a){{}}));\n");
    let free_defined = "void k(auto a) requires (ok(decltype(a){})) {}\n";
    let declared =
        format!("{free}template<class T> struct G {{ void k(auto) requires (ok(T{{}})); }};\n");
    let defined =
        format!("{free_defined}template<class T> void G<T>::k(auto) requires (ok(T{{}})) {{}}\n");
    let use_ = "void use() { k(n::X{}); }\n";
    std::fs::write(dir.join("p.hpp"), &declared).unwrap();
    std::fs::write(dir.join("main.cpp"), format!("{defined}{use_}")).unwrap();
    // A member defined outside its class has no declaration image, so the
    // second module is replayed from its source.
    for (file, first, second) in
        [("image.cppm", &free, free_defined), ("source.cppm", &declared, &defined)]
    {
        let interface = format!("export module lib;\nexport {{\n{first}}}\n{second}");
        std::fs::write(dir.join(file), interface).unwrap();
    }
    std::fs::write(dir.join("import.cpp"), format!("import lib;\n{use_}")).unwrap();
    std::fs::write(dir.join("impl.cpp"), "import lib;\nvoid use() {}\n").unwrap();
    let coverage = |args: &[&str]| {
        let mut all = vec!["-fsyntax-only", "-fkiln-dump-selection-coverage"];
        all.extend_from_slice(args);
        let out = kiln(&dir, &all);
        let diagnostic = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {diagnostic}");
        let dump = String::from_utf8(out.stdout).unwrap();
        let mut lines: Vec<String> =
            dump.lines().filter(|l| l.starts_with("coverage  ")).map(str::to_owned).collect();
        lines.sort();
        (lines, diagnostic)
    };
    let make = |args: &[&str]| {
        let out = kiln(&dir, args);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    let answers = |lines: &[String]| {
        let count = |s: &str| lines.iter().filter(|l| l.contains(s)).count();
        let part = "part=Constraint[0] twins=";
        let open = |l: &&String| l.contains("  incomplete(key-account#") && l.contains(part);
        let open = lines.iter().filter(open).count();
        (count(&format!("  complete {part}")), open)
    };
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let keys = "-fkiln-written-ref-keys";
        make(&[compat, keys, "-x", "c++-header", "p.hpp", "-o", "p.pch"]);
        let (restored, why) = coverage(&[compat, "-v", "-include-pch", "p.pch", "main.cpp"]);
        assert!(why.contains("matches; restoring it"), "{why}");
        let (textual, _) = coverage(&[compat, keys, "-include", "p.hpp", "main.cpp"]);
        assert_eq!(restored, textual, "{compat}");
        assert_eq!(answers(&textual), (2, 2), "{textual:#?}");
        let image = [compat, keys, "-fkiln-bmi-image"];
        for (module, unused) in [("image", 2), ("source", 4)] {
            let mut build = image.to_vec();
            let source = format!("{module}.cppm");
            build.extend(["--precompile", "-x", "c++-module", &source, "-o", "lib.pcm"]);
            make(&build);
            for (file, expected) in [("impl.cpp", (unused, 0)), ("import.cpp", (unused - 2, 2))] {
                let mut read = image.to_vec();
                read.extend(["-v", "-fmodule-file=lib=lib.pcm", file]);
                let (imported, why) = coverage(&read);
                let from_image = why.contains("imported 'lib' from its declaration image");
                assert_eq!(from_image, module == "image", "{why}");
                assert_eq!(answers(&imported), expected, "{module} {file}: {imported:#?}");
            }
        }
    }
}

/// spec/ast.md §18.14.12 (WP-5838): with the testing option that omits the
/// place of `++`'s completion (WP-5819), the partial match of its operand has
/// a bare missing place, which charges its account. All its rows are there,
/// so it does not open its own template, and the site inside the partial
/// stays complete. Another charge, here that of a key that relies on it, does
/// open the template of the key that has it: the concept answers `KeyAccount`
/// at both of its sites. Clang 19 and 22 accept both programs.
#[test]
fn a_missing_place_opens_the_template_of_a_relying_key_only() {
    let own = "template <class T> struct X { static constexpr bool v = true; using t = int; };\n\
         template <class T, class U> struct F;\n\
         template <class R> struct F<R(), typename X<R>::t> { int x; };\n\
         struct T1 {};\n\
         void g(F<T1(), int> *p) { ++p; }\n";
    let relying = "template <class T> struct F;\n\
         template <class R> struct F<R()> { static constexpr long n = 1; };\n\
         struct T1 {};\n\
         template <class T> concept K = F<T()>::n == 1;\n\
         static_assert(K<T1>);\n\
         void g(F<T1()> *p) { ++p; }\n";
    let dir = scratch("selection-coverage-missing-place");
    let relying_sites = |answer: &str| {
        let line = format!("{answer} part=Constraint[0] rows=2");
        vec![format!("coverage  4:40  {line}"), format!("coverage  4:42  {line}")]
    };
    for (file, source, want) in [
        ("own.cpp", own, vec!["coverage  3:49  complete part=Args[0] rows=1".to_owned()]),
        ("relying.cpp", relying, relying_sites("incomplete(key-account#1)")),
    ] {
        std::fs::write(dir.join(file), source).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            // No verifier: it reports the missing place as an error.
            let run = |args: &[&str]| {
                Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
                    .current_dir(&dir)
                    .env_remove("KILN_VERIFY_WRITTEN_REFS")
                    .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", compat])
                    .arg("-fkiln-omit-completion-places-for-testing")
                    .args(args)
                    .args(["-fsyntax-only", file])
                    .output()
                    .unwrap()
            };
            let out = run(&["-fkiln-dump-selection-coverage"]);
            assert!(
                out.status.success(),
                "{compat} {file}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let coverage = String::from_utf8(out.stdout).unwrap();
            let sites: Vec<_> =
                coverage.lines().filter(|line| line.starts_with("coverage  ")).collect();
            assert_eq!(sites, want, "{compat} {file}: {coverage}");
            let dump = run(&["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"]).stdout;
            let dump = String::from_utf8(dump).unwrap();
            let charged = |line: &&str| line.ends_with(" unaccounted-place=1");
            assert_eq!(dump.lines().filter(charged).count(), 1, "{compat} {file}: {dump}");
        }
    }
}
