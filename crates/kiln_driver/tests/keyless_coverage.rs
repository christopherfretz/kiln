//! Selection coverage of the names a key without an account checks
//! (spec/ast.md §18.19, WP-5815): never `complete`, in the dump and in the
//! two dependent-site admission queries.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Output};

use kiln_ast::ns_lookup::SplitSide;
use kiln_ast::written_refs::{REF_DEPENDENT, RefRole, SelectionCoverage};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{
    DependentRespellSpelling, OpeningWrapSegment, RequalSession, TemplateIdObserver,
    dependent_site_admissible, dependent_site_respell_admissible,
};
use scratch::scratch;

const COMPATS: [&str; 2] = ["19", "22"];

/// What every program starts with. `pick` is the name the clauses look up.
const TYPES: &str = "namespace legacy {
struct Y { using type = Y; };
constexpr bool pick(Y) { return true; }
template<class T, class U> concept Same = __is_same(T, U);
// CUT
";

/// `CL` is the clause; its names all get a row, so on a key with an account
/// the answer would be `complete`.
const CLAUSE: &str = "requires (pick(T{}))";

struct Row {
    name: &'static str,
    std: &'static str,
    /// The declarations, inside `legacy`.
    decls: &'static str,
    /// The use, after `legacy`.
    used: &'static str,
}

const fn row(name: &'static str, decls: &'static str, used: &'static str) -> Row {
    Row { name, std: "-std=c++20", decls, used }
}

/// One program for each kind of check whose key has no account.
const KEYLESS: &[Row] = &[
    row(
        "implicit ==, member",
        "template<class T> struct U { int v; std::strong_ordering operator<=>(const U &) const CL = default; };",
        "bool r = legacy::U<legacy::Y>{1} == legacy::U<legacy::Y>{1};",
    ),
    row(
        "implicit ==, friend",
        "template<class T> struct U { int v; friend std::strong_ordering operator<=>(const U &, const U &) CL = default; };",
        "bool r = legacy::U<legacy::Y>{1} == legacy::U<legacy::Y>{1};",
    ),
    row(
        "implicit ==, nested class",
        "template<class P> struct O { template<class T> struct U { int v; std::strong_ordering operator<=>(const U &) const CL = default; }; };",
        "bool r = legacy::O<int>::U<legacy::Y>{1} == legacy::O<int>::U<legacy::Y>{1};",
    ),
    row(
        "implicit guide, constructor",
        "template<class T> struct U { U(T) CL {} };",
        "legacy::U r{legacy::Y{}};",
    ),
    row(
        "implicit guide, class head",
        "template<class T> CL struct U { U(T) {} };",
        "legacy::U r{legacy::Y{}};",
    ),
    row(
        "implicit guide, alias template",
        "template<class T> CL struct B { B(T, int) {} }; template<class T> using U = B<T>;",
        "legacy::U r{legacy::Y{}, 1};",
    ),
    Row {
        name: "implicit guide, inherited constructor",
        std: "-std=c++23",
        decls: "template<class T> struct B { B(T) CL {} }; template<class T> struct U : B<T> { using B<T>::B; };",
        used: "legacy::U r{legacy::Y{}};",
    },
    row(
        "abbreviated member template",
        "template<class T> struct U { int f(auto) CL { return 0; } };",
        "int r = legacy::U<legacy::Y>{}.f(1);",
    ),
    row(
        "generic lambda in a function template",
        "template<class T> int U() { return [](auto) CL { return 0; }(1); }",
        "int r = legacy::U<legacy::Y>();",
    ),
    row(
        "lambda in a function template",
        "template<class T> int U() { return [](int) CL { return 0; }(1); }",
        "int r = legacy::U<legacy::Y>();",
    ),
    row(
        "conversion function of a lambda",
        "template<class T> int U() { int (*p)(int) = [](int) CL { return 0; }; return p(1); }",
        "int r = legacy::U<legacy::Y>();",
    ),
    row(
        "lambda in a variable template",
        "template<class T> int U = [](int) CL { return 0; }(1);",
        "int r = legacy::U<legacy::Y>;",
    ),
    row(
        "generic lambda outside a template",
        "int U = []<class T>(T) CL { return 0; }(Y{});",
        "int r = legacy::U;",
    ),
    row(
        "explicit specialization of a member template",
        "template<class P> struct U { template<class T> CL int f(T) { return 0; } };\n\
         template<> template<class T> CL int U<int>::f(T) { return 1; }",
        "int r = legacy::U<int>{}.f(legacy::Y{});",
    ),
];

/// The same forms with `pick` where no key without an account checks it.
const CONTROLS: &[Row] = &[
    row(
        "implicit ==: the clause of a hand-written ==",
        "template<class T> struct U { int v; bool operator==(const U &) const CL = default; };",
        "bool r = legacy::U<legacy::Y>{1} == legacy::U<legacy::Y>{1};",
    ),
    row(
        "implicit ==: never compared for equality",
        "template<class T> struct U { int v; std::strong_ordering operator<=>(const U &) const CL = default; };",
        "bool r = legacy::U<legacy::Y>{1} < legacy::U<legacy::Y>{1};",
    ),
    row(
        "implicit guide: the constructor's body",
        "template<class T> struct U { U(T) requires (sizeof(T) == 1) { pick(T{}); } };",
        "legacy::U r{legacy::Y{}};",
    ),
    row(
        "implicit guide: named with its arguments",
        "template<class T> struct U { U(T) CL {} };",
        "legacy::U<legacy::Y> r{legacy::Y{}};",
    ),
    row(
        "implicit guide: the clause of a written guide",
        "template<class T> struct U { U(T, int) {} }; template<class T> CL U(T) -> U<T>; template<class T> void g() { pick(T{}); }",
        "void r() { legacy::g<legacy::Y>(); }",
    ),
    row(
        "abbreviated member template: its body",
        "template<class T> struct U { int f(auto) requires (sizeof(T) == 1) { return pick(T{}); } };",
        "int r = legacy::U<legacy::Y>{}.f(1);",
    ),
    row(
        "lambda in a function template: its body and the code around it",
        "template<class T> int U() { pick(T{}); return [](auto) requires (sizeof(T) == 1) { return pick(T{}); }(1); }",
        "int r = legacy::U<legacy::Y>();",
    ),
    row(
        "lambda in a variable template: the code around it",
        "template<class T> int U = [](int) requires (sizeof(T) == 1) { return 0; }(1) + pick(T{});",
        "int r = legacy::U<legacy::Y>;",
    ),
    row(
        "generic lambda outside a template: its body",
        "int U = []<class T>(T) requires (sizeof(T) == 1) { return pick(T{}); }(Y{});",
        "int r = legacy::U;",
    ),
    row(
        "explicit specialization: the member of another specialization",
        "template<class P> struct U { template<class T> CL int f(T) { return 0; } };",
        "int r = legacy::U<char>{}.f(legacy::Y{});",
    ),
];

fn declarations(row: &Row) -> String {
    let compare = if row.decls.contains("<=>") { "#include <compare>" } else { "" };
    format!("{compare}\n{TYPES}{}\n}}\n", row.decls.replace("CL", CLAUSE))
}

fn kiln(dir: &Path, args: &[&str]) -> Output {
    Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .arg("-w")
        .args(args)
        .output()
        .unwrap()
}

fn succeeded(out: Output, what: &str) -> String {
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{what}: {stderr}");
    String::from_utf8(out.stdout).unwrap()
}

/// The answers at the calls of `pick` in `source`, a template's own ones.
/// `file` is the dump's prefix of a position (empty for the main file).
fn answers(dump: &str, source: &str, file: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (line, text) in source.lines().enumerate() {
        for (col, _) in text.match_indices("pick(T{})") {
            let at = format!("{file}{}:{}", line + 1, col + 1);
            let answer = dump
                .lines()
                .find_map(|l| l.strip_prefix("coverage  ")?.strip_prefix(&at)?.strip_prefix("  "))
                .unwrap_or_else(|| panic!("no coverage line for {at}\n{dump}"));
            // Key numbers depend on what else the unit substitutes.
            let answer = answer.split([' ', '#']).next().unwrap();
            out.push((at[file.len()..].to_owned(), answer.to_owned()));
        }
    }
    assert!(!out.is_empty(), "{source}");
    out
}

fn dump_text(dir: &Path, row: &Row, compat: &str) -> String {
    let compat = format!("-fclang-compat={compat}");
    let args = [
        row.std,
        &compat,
        "-fkiln-written-ref-keys",
        "-fkiln-dump-selection-coverage",
        "-fsyntax-only",
        "main.cpp",
    ];
    succeeded(kiln(dir, &args), row.name)
}

#[test]
fn a_key_without_an_account_leaves_no_complete_name() {
    let dir = scratch("keyless-coverage");
    for row in KEYLESS {
        let source = format!("{}{}\n", declarations(row), row.used);
        std::fs::write(dir.join("main.cpp"), &source).unwrap();
        for compat in COMPATS {
            for (at, answer) in answers(&dump_text(&dir, row, compat), &source, "") {
                // The clause an explicit specialization writes itself has no
                // region yet.
                let own = row.name.starts_with("explicit") && at.starts_with("8:");
                let expected = if own {
                    "incomplete(open-group(no-region))"
                } else {
                    "incomplete(key-account"
                };
                assert_eq!(answer, expected, "{} at {at}, level {compat}\n{source}", row.name);
            }
        }
    }
}

#[test]
fn names_outside_the_checked_constraints_stay_complete() {
    let dir = scratch("keyless-coverage-controls");
    for row in CONTROLS {
        let source = format!("{}{}\n", declarations(row), row.used);
        std::fs::write(dir.join("main.cpp"), &source).unwrap();
        for compat in COMPATS {
            for (at, answer) in answers(&dump_text(&dir, row, compat), &source, "") {
                assert_eq!(answer, "complete", "{} at {at}, level {compat}\n{source}", row.name);
            }
        }
    }
}

/// A key with an open account covers the parts of its kind. A row it leaves
/// elsewhere closes nothing there, and the self-check of the dump agrees.
#[test]
fn a_row_outside_the_region_of_an_open_key_closes_nothing() {
    let dir = scratch("keyless-coverage-foreign");
    // Source, the key, the name outside its region, the names inside.
    let cases = [
        (
            "namespace legacy { struct Y { int m; }; Y pick(Y);
template<class T, class S> struct U {
  static int f(T a, decltype(pick(a)) b) requires requires(S s) { s == a; s != a; } { return 0; }
  static int f(const T&, char) { return 1; } }; }
int r = legacy::U<legacy::Y, char>::f(legacy::Y{}, 'a');
",
            "sat:legacy::U<legacy::Y, char>::f@3:14",
            "3:30",
            &["3:69", "3:77"][..],
        ),
        (
            "template<class A, class B> struct same { static constexpr bool value = false; };
template<class A> struct same<A, A> { static constexpr bool value = true; };
struct Base { struct In { int k; }; };
template<class T> struct Box : T {
  using typename T::In;
  template<class U, class V = const In&> struct Q { static constexpr bool ok = same<V, const In&>::value; };
  static constexpr bool w = Q<char>::ok;
};
bool r = Box<Base>::Q<char>::ok && Box<Base>::w;
",
            "default:Box::Q@6:49",
            "6:94",
            &["6:37"][..],
        ),
    ];
    for (source, key, outside, inside) in cases {
        std::fs::write(dir.join("main.cpp"), source).unwrap();
        for compat in COMPATS {
            let args = [
                "-std=c++20",
                &format!("-fclang-compat={compat}"),
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-fkiln-dump-selection-coverage",
                "main.cpp",
            ];
            let dump = succeeded(kiln(&dir, &args), key);
            let summary = dump
                .lines()
                .find(|l| l.starts_with(&format!("keys  key={key}")) && l.contains(" rows="))
                .unwrap_or_else(|| panic!("no key {key}\n{dump}"));
            assert!(summary.contains("unaccounted=1 foreign=1"), "{summary}");
            let answer = |at: &str| {
                let line = dump.lines().find(|l| l.starts_with(&format!("coverage  {at}  ")));
                line.unwrap_or_else(|| panic!("no answer at {at}\n{dump}")).to_owned()
            };
            assert!(answer(outside).contains("  complete "), "{}", answer(outside));
            for at in inside {
                assert!(answer(at).contains("  incomplete("), "{}", answer(at));
            }
        }
    }
}

/// The names inside a type-constraint, a macro and a disjunction, and the
/// three programs the fault was found with.
#[test]
fn every_name_of_the_constraint_is_closed() {
    let dir = scratch("keyless-coverage-names");
    let programs = [
        (
            "type-constraint",
            "template<class T> struct U { int f(Same<typename T::type> auto) { return 0; } };\n\
             int r = U<Y>{}.f(Y{});\n",
            &["type> auto"][..],
        ),
        (
            "type-constraint of a lambda",
            "template<class T> int U() { return [](Same<typename T::type> auto) { return 0; }(Y{}); }\n\
             int r = U<Y>();\n",
            &["type> auto"],
        ),
        (
            "clause from a macro",
            "#define CHECK(X) requires (X && noexcept(pick(T{})))\n\
             constexpr bool pick(int) noexcept { return true; }\n\
             template<class T> int U() { return [](int) CHECK(pick(T{}) || true) { return 0; }(1); }\n\
             int r = U<Y>();\n",
            &["pick(T{})))", "pick(T{}) || true"],
        ),
        (
            "the arm a disjunction never reaches",
            "template<class T> int U() { return [](int) requires (pick(T{})) || (noexcept(pick(T{}))) { return 0; }(1); }\n\
             int r = U<Y>();\n",
            &["pick(T{})) ||", "pick(T{}))) {"],
        ),
        (
            "class head and constructor template of one guide",
            "template<class T> requires (pick(T{})) struct U { T a = T{}; void g() { pick(T{}); } \
             template<class Q> requires (sizeof(pick(Q{})) == 1) U(T, Q) requires (pick(Q{})) {} };\n\
             U r{Y{}, Y{}};\n",
            &["pick(T{})) struct", "pick(Q{})) ==", "pick(Q{})) {}"],
        ),
    ];
    for (name, program, names) in programs {
        let source = format!("\n{TYPES}{program}}}\n");
        std::fs::write(dir.join("main.cpp"), &source).unwrap();
        for compat in COMPATS {
            let dump = dump_text(&dir, &row(name, "", ""), compat);
            for n in names {
                let (line, col) = source
                    .lines()
                    .enumerate()
                    .find_map(|(i, l)| Some((i + 1, l.find(n)? + 1)))
                    .unwrap();
                let start = format!("coverage  {line}:{col}  incomplete(key-account");
                assert!(dump.contains(&start), "{name}: {n}, level {compat}\n{dump}");
            }
        }
    }
}

/// The constraint is closed wherever an `#include` cuts it, and the names
/// before and after it, in either file, are not.
#[test]
fn a_constraint_cut_by_an_include_is_closed() {
    let dir = scratch("keyless-coverage-include");
    // The text of the file, and the text around its `#include`.
    let programs = [
        ("whole clause", "requires (pick(T{}) || noexcept(pick(T{})))\n", "", ""),
        ("start", "requires (pick(T{}) || noexcept(pick(\n", "", "T{})))"),
        ("end", "pick(T{})))\n", "requires (pick(T{}) || noexcept(", ""),
        ("middle", "pick(T{})\n", "requires (pick(T{}) || noexcept(", "))"),
    ];
    for (name, included, before, after) in programs {
        std::fs::write(dir.join("clause.inc"), included).unwrap();
        let source = format!(
            "\n{TYPES}template<class T> struct Before {{ void g() {{ pick(T{{}}); }} }};\n\
             template struct Before<Y>;\n\
             int r = []<class T>(T) {before}\n#include \"clause.inc\"\n\
             {after} {{ pick(T{{}}); return 0; }}(Y{{}});\n}}\n"
        );
        std::fs::write(dir.join("main.cpp"), &source).unwrap();
        for compat in COMPATS {
            let dump = dump_text(&dir, &row(name, "", ""), compat);
            let mut closed = 0;
            for (file, text) in [("", source.as_str()), ("clause.inc:", included)] {
                for (line, text) in text.lines().enumerate() {
                    if text.starts_with("constexpr") {
                        continue;
                    }
                    for (col, _) in text.match_indices("pick(") {
                        let at = format!("coverage  {file}{}:{}  ", line + 1, col + 1);
                        let answer = dump.lines().find_map(|l| l.strip_prefix(&at));
                        let outside = text.contains("void g()") || text.contains("return 0;");
                        let expected = if outside { "complete" } else { "incomplete(key-account" };
                        assert!(
                            answer.is_some_and(|a| a.starts_with(expected)),
                            "{name}: {at}{answer:?}, level {compat}\n{dump}"
                        );
                        closed += usize::from(!outside);
                    }
                }
            }
            assert_eq!(closed, 2, "{name}, level {compat}");
        }
    }
}

#[test]
fn a_spaceship_and_its_implicit_equality_answer_alike() {
    let dir = scratch("keyless-coverage-uvr");
    let clause = "requires requires { this->t().m; } = default; };";
    let source = format!(
        "#include <compare>\nstruct Y {{ int m = 1; }};\n\
         template<class T> struct U {{ int v; T t() const; std::strong_ordering operator<=>(const U &) const {clause}\n\
         bool b = U<Y>{{1}} == U<Y>{{1}};\n\
         template<class T> struct V {{ int v; T t() const; bool operator==(const V &) const {clause}\n\
         bool c = V<Y>{{1}} == V<Y>{{1}};\n\
         template<class T> struct R {{ int v; T t() const; std::strong_ordering operator<=>(const R &) const {clause}\n\
         bool d = R<Y>{{1}} < R<Y>{{1}};\n"
    );
    std::fs::write(dir.join("main.cpp"), &source).unwrap();
    for compat in COMPATS {
        let dump = dump_text(&dir, &row("three clauses", "", ""), compat);
        for line in [3, 5, 7] {
            let text = source.lines().nth(line - 1).unwrap();
            let at = format!("coverage  {line}:{}  ", text.find("m; }").unwrap() + 1);
            let answer = dump.lines().find_map(|l| l.strip_prefix(&at)).unwrap_or("none");
            assert!(
                answer.starts_with("incomplete(key-account"),
                "{at}{answer}, level {compat}
{dump}"
            );
        }
    }
}

/// The key and the clause can come from a precompiled header or a module.
#[test]
fn prefix_and_module_answer_like_the_text() {
    let dir = scratch("keyless-coverage-carry");
    for row in KEYLESS {
        let decls = declarations(row);
        for compat in COMPATS {
            let level = format!("-fclang-compat={compat}");
            for used_in_header in [false, true] {
                let what =
                    format!("{}, level {compat}, used in header: {used_in_header}", row.name);
                let (header, main) = if used_in_header {
                    (
                        format!(
                            "{decls}{}\n",
                            row.used
                                .replacen("int r", "inline int r", 1)
                                .replacen("bool r", "inline bool r", 1)
                                .replacen("legacy::U r", "inline legacy::U r", 1)
                        ),
                        "\n".to_owned(),
                    )
                } else {
                    (decls.clone(), format!("{}\n", row.used))
                };
                std::fs::write(dir.join("p.hpp"), &header).unwrap();
                std::fs::write(dir.join("main.cpp"), &main).unwrap();
                let dump = |args: &[&str]| {
                    let all: Vec<&str> = [
                        row.std,
                        &level,
                        "-v",
                        "-fkiln-written-ref-keys",
                        "-fkiln-dump-selection-coverage",
                        "-fsyntax-only",
                    ]
                    .into_iter()
                    .chain(args.iter().copied())
                    .collect();
                    let out = kiln(&dir, &all);
                    let stderr = String::from_utf8(out.stderr.clone()).unwrap();
                    (succeeded(out, &what), stderr)
                };
                let (text, _) = dump(&["-include", "p.hpp", "main.cpp"]);
                let expected = answers(&text, &header, "p.hpp:");
                assert!(expected.iter().all(|(_, a)| a != "complete"), "{what}: {expected:?}");

                let pch = kiln(
                    &dir,
                    &[
                        row.std,
                        &level,
                        "-fkiln-written-ref-keys",
                        "-x",
                        "c++-header",
                        "p.hpp",
                        "-o",
                        "p.pch",
                    ],
                );
                succeeded(pch, &what);
                let (restored, log) = dump(&["-include-pch", "p.pch", "main.cpp"]);
                assert!(log.contains("matches; restoring it"), "{what}: {log}");
                assert_eq!(answers(&restored, &header, "p.hpp:"), expected, "{what}: PCH");

                let (first, rest) = header.split_once('\n').unwrap();
                let rest = rest.replacen("namespace legacy {", "export namespace legacy {", 1);
                let module = format!("module;\n{first}\nexport module m;\n{rest}");
                std::fs::write(dir.join("m.cppm"), &module).unwrap();
                std::fs::write(dir.join("main.cpp"), format!("{first}\nimport m;\n{main}"))
                    .unwrap();
                let made = kiln(
                    &dir,
                    &[
                        row.std,
                        &level,
                        "-fkiln-written-ref-keys",
                        "-fkiln-bmi-image",
                        "--precompile",
                        "-x",
                        "c++-module",
                        "m.cppm",
                        "-o",
                        "m.pcm",
                    ],
                );
                succeeded(made, &what);
                let (imported, _) =
                    dump(&["-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "main.cpp"]);
                let imported = answers(&imported, &module, "m.cppm:");
                assert!(
                    imported.iter().all(|(_, a)| a != "complete"),
                    "{what}: module: {imported:?}"
                );
            }
        }
    }
}

/// The answers of both admission queries at the site of `pick`, and the
/// holder coverage of the entity that writes it.
struct Admissions {
    kept: String,
    respelled: String,
    holder: SelectionCoverage,
}

fn admissions(row: &Row, compat: u8) -> Admissions {
    let source = format!("{}{}\n", declarations(row), row.used);
    let dir = scratch("keyless-admission");
    let path = dir.join("main.cpp");
    std::fs::write(&path, &source).unwrap();
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.record_lookups = true;
    let args = [
        row.std.to_owned(),
        "-fsyntax-only".to_owned(),
        "-w".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_string_lossy().into_owned(),
    ];
    let mut out = None;
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let ast = fe.ast;
        let main = fe.main_file.unwrap();
        let at = |n: &str| fe.sm.loc(main, u32::try_from(source.find(n).unwrap()).unwrap());
        let opening = ast
            .namespace_defs()
            .map(|n| n.decl)
            .find(|&d| {
                ast.decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == "legacy")
            })
            .unwrap();
        let cut = at("// CUT");
        let segments = [
            OpeningWrapSegment { opening, start: None, end: Some(cut), side: SplitSide::Moved },
            OpeningWrapSegment { opening, start: Some(cut), end: None, side: SplitSide::Retained },
        ];
        let root = ast.symbols().intern("modern");
        let session = RequalSession::with_split_segments(
            ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[opening],
            &segments,
            root,
            &[],
        )
        .unwrap();
        let offset = fe.sm.offset_of(at("pick(T{})"));
        let site = ast
            .written_refs
            .iter()
            .find_map(|(id, r)| {
                (r.role == RefRole::Expr
                    && r.flags & REF_DEPENDENT != 0
                    && fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo)) == offset)
                    .then_some(id)
            })
            .unwrap();
        let spelled = [root];
        let kept = dependent_site_admissible(&session, site, TemplateIdObserver::CXX20);
        let respelled = dependent_site_respell_admissible(
            &session,
            site,
            DependentRespellSpelling::rooted(&spelled),
            TemplateIdObserver::CXX20,
        );
        let refs = &ast.written_refs;
        let index = refs.selection_coverage_index(ast, fe.sm);
        out = Some(Admissions {
            kept: format!("{:?}", kept.map(|_| ())),
            respelled: format!("{:?}", respelled.map(|_| ())),
            holder: refs.holder_coverage(ast, &index, refs.get(site).enclosing.unwrap()),
        });
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{}: {:?}\n{source}", row.name, report.first_error);
    out.unwrap()
}

#[test]
fn no_admission_over_a_key_without_an_account() {
    for row in KEYLESS {
        for compat in [19, 22] {
            let a = admissions(row, compat);
            let what = format!("{}, level {compat}", row.name);
            assert!(a.kept.contains("KeyAccount"), "{what}: {}", a.kept);
            assert!(a.respelled.contains("KeyAccount"), "{what}: {}", a.respelled);
            assert_ne!(a.holder, SelectionCoverage::Complete, "{what}");
        }
    }
}

#[test]
fn an_accounted_clause_is_still_admitted() {
    for row in CONTROLS {
        for compat in [19, 22] {
            let a = admissions(row, compat);
            let what = format!("{}, level {compat}", row.name);
            println!("{what}: {} / {} / {:?}", a.kept, a.respelled, a.holder);
            assert!(!a.kept.contains("KeyAccount"), "{what}: {}", a.kept);
            assert!(!a.respelled.contains("KeyAccount"), "{what}: {}", a.respelled);
        }
    }
}
