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
            for site in &sites {
                let lines = section(&dump, site);
                let expected = format!("complete part={part} twins=");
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
            assert!(line.starts_with("incomplete(key-account#"), "{line}");
            assert!(line.contains(" part=NttpType[1] twins="), "{line}");
        }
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
            let prefix = format!("complete part=AliasType[0] twins={twin} rows=");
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
        assert!(dump.contains("complete part=DefaultArg[0]"), "{dump}");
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
    let c7_line = source.lines().position(|l| l.contains("struct C7")).unwrap() + 1;
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(
            &dir,
            &[compat, "-fsyntax-only", "-fkiln-dump-selection-coverage", "discarded.cpp"],
        );
        assert!(out.status.success(), "{compat}\n{}", String::from_utf8_lossy(&out.stderr));
        let dump = String::from_utf8(out.stdout).unwrap();
        for (line_num, site) in &sites {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            if *line_num == c7_line {
                assert!(
                    line.starts_with("complete ") && !line.ends_with(" rows=0"),
                    "{compat} C7 {site}: {line}\n{dump}"
                );
            } else {
                assert!(
                    line.starts_with("incomplete(uncovered(discarded-alias-arg))"),
                    "{compat} {site}: {line}\n{dump}"
                );
            }
        }
    }
}

#[test]
fn partially_discarding_alias_declaration_nodes_refuse() {
    let dir = scratch("selection-coverage-partial-discard-alias");
    let source = "template<class A, class B> using First = A;\n\
                  template<class> constexpr bool T1 = false;\n\
                  template<class> struct Box {};\n\
                  struct X { using a = int; using kept = int; };\n\
                  template<class T> void h1(T) noexcept(T1<First<int, void(typename T::a)>>) {}\n\
                  template<class T> void h2(T) noexcept(T1<First<int, int (*)(typename T::a)>>) {}\n\
                  template<class T> void h3(T) noexcept(T1<First<int, Box<void(typename T::a)>>>) {}\n\
                  template<class T> void h4(T) { static_assert(!T1<First<int, void(typename T::a)>>); }\n\
                  template<class T> constexpr bool v5 = T1<First<int, void(typename T::a)>>;\n\
                  template<class T> void h6(T) noexcept(T1<First<int, typename T::a*>>) {}\n\
                  template<class T> void h7(T) noexcept(T1<First<typename T::kept, void(typename T::a)>>) {}\n\
                  #define WRAP_FIRST(D) T1<First<int, D>>\n\
                  template<class T> void h8(T) noexcept(WRAP_FIRST(void(typename T::a))) {}\n\
                  void u() {\n\
                      h1(X{}); h2(X{}); h3(X{}); h4(X{}); (void)v5<X>;\n\
                      h6(X{}); h8(X{});\n\
                  }\n";
    std::fs::write(dir.join("first.cpp"), source).unwrap();
    let discarded_sites: Vec<String> = positions(source, "T::a")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("{line}:{}", col.parse::<usize>().unwrap() + 3)
        })
        .collect();
    assert_eq!(discarded_sites.len(), 8);
    let kept_sites: Vec<String> = positions(source, "T::kept")
        .into_iter()
        .map(|pos| {
            let (line, col) = pos.split_once(':').unwrap();
            format!("{line}:{}", col.parse::<usize>().unwrap() + 3)
        })
        .collect();
    assert_eq!(kept_sites.len(), 1);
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
        for site in &kept_sites {
            let lines = section(&dump, site);
            let [line] = lines.as_slice() else { panic!("{compat} {site}\n{dump}") };
            assert!(line.starts_with("complete "), "{compat} kept {site}: {line}\n{dump}");
        }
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
