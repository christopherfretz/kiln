//! A class or an enumeration that no template declares can still be made from
//! one (`struct D : Y<int> {}`, `enum G : Tr<int>::type {}`), and then another
//! specialization changes the answer of a constraint about it (spec/ast.md
//! §18.14.4, WP-5645). No key names that specialization, so the check counts
//! a miss, in every form that a constraint can be written in.
//!
//! `constraint_closed_types.grid` has the questions. Each is a program of its
//! own, compiled with and without `-DFLIP` at levels 22 and 19.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

const GRID: &str = include_str!("constraint_closed_types.grid");

const BEFORE: &str = "template<class T> T &&DV() noexcept;\n\
    template<class T> concept Any = true;\n";

/// The forms that a constraint is written in. `#` is the clause about the
/// argument, whose type each form writes in its own way.
const HEADS: [(&str, &str, &str); 5] = [
    ("auto", "decltype(u)", "char (&f(auto u))[2] requires (#);\nchar (&f(...))[1];\n"),
    (
        "lambda",
        "decltype(u)",
        "using Lam = decltype([](auto u) -> char (&)[2] requires (#) \
         { return *(char (*)[2])nullptr; });\n\
         struct Ov : Lam { using Lam::operator(); char (&operator()(...) const)[1]; } f;\n",
    ),
    (
        "constructor",
        "decltype(u)",
        "struct R { R(auto u) requires (#); };\nchar (&f(R))[2];\nchar (&f(...))[1];\n",
    ),
    (
        "written head",
        "V",
        "template<class V> char (&f(V u))[2] requires (#);\nchar (&f(...))[1];\n",
    ),
    ("concept", "V", "template<class V> concept K = #;\n"),
];

/// A question of the grid.
struct Row<'a> {
    form: &'a str,
    types: &'a str,
    /// The answer without and with `-DFLIP`: 2 when the constraint holds.
    answers: [char; 2],
    /// For each head, whether the alias that asks has a certificate: `-` not,
    /// `C` with both answers.
    certified: &'a str,
    clause: &'a str,
    arg: &'a str,
}

fn rows() -> Vec<Row<'static>> {
    let mut rows = Vec::new();
    for form in GRID.split("\n= ").skip(1) {
        let (name, rest) = form.split_once('\n').unwrap();
        let (types, table) = rest.split_once("\n--\n").unwrap();
        for line in table.lines().filter(|l| !l.is_empty()) {
            let mut cells = line.split(" | ");
            let [answers, certified, _main, clause, arg] =
                std::array::from_fn(|_| cells.next().unwrap_or_else(|| panic!("{line}")).trim());
            assert_eq!((cells.next(), certified.len()), (None, HEADS.len()), "{line}");
            let mut answers = answers.chars();
            let answers = std::array::from_fn(|_| answers.next().unwrap());
            rows.push(Row { form: name, types, answers, certified, clause, arg });
        }
    }
    rows
}

/// The dump of `source`, which has to compile.
fn dump(dir: &Path, source: &str, level: &str, flip: bool) -> String {
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-w", "-fsyntax-only"])
        .args(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg(format!("-fclang-compat={level}"))
        .args(flip.then_some("-DFLIP"))
        .arg("a.cpp")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "level {level}, FLIP {flip}:\n{stderr}\n{source}");
    String::from_utf8(out.stdout).unwrap()
}

/// Asks every question of the grid in form `head`. `A<T>` has the answer in
/// its type, so the certificate of its key speaks for the answer.
fn ask(head: usize) {
    let (name, param, decl) = HEADS[head];
    let dir = scratch(&format!("constraint-closed-types-{head}"));
    let asks = if name == "concept" { "K<T> ? 2 : 1" } else { "sizeof(f(DV<T>()))" };
    let mut wrong = String::new();
    for row in rows() {
        let clause = row.clause.replace('@', param);
        let decl = decl.replace('#', &clause);
        let expected = row.certified.chars().nth(head).unwrap();
        for level in ["22", "19"] {
            let mut found = String::new();
            for (flip, answer) in [false, true].into_iter().zip(row.answers) {
                let (types, arg) = (row.types, row.arg);
                let source = format!(
                    "{BEFORE}{types}\n{decl}template<class T> using A = int[{asks}];\n\
                     A<{arg}> x;\nstatic_assert(sizeof(x) == {answer} * sizeof(int));\n"
                );
                let text = dump(&dir, &source, level, flip);
                let mut keys = text.lines().filter(|l| l.starts_with("keys  key=alias:A@"));
                let key = keys.find(|l| l.contains(" rows=")).unwrap_or_else(|| panic!("{source}"));
                found.push(if key.ends_with(" cert=1") { 'C' } else { '-' });
            }
            if found != String::from_iter([expected; 2]) {
                let Row { form, clause, arg, .. } = row;
                writeln!(wrong, "{form}: {clause} of {arg}, {name}, level {level}: {found}")
                    .unwrap();
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// No question whose answer another specialization changes is certified, in
/// any form.
#[test]
fn no_row_expects_a_false_certificate() {
    let rows = rows();
    assert!(rows.len() > 400, "{}", rows.len());
    for Row { form, answers, certified, clause, arg, .. } in rows {
        assert!(certified.chars().all(|c| matches!(c, '-' | 'C')), "{form}: {certified}");
        let flips = answers[0] != answers[1];
        assert!(!(flips && certified.contains('C')), "{form}: {clause} of {arg}: {certified}");
    }
}

#[test]
fn an_abbreviated_template_asks_about_closed_types() {
    ask(0);
}

#[test]
fn a_generic_lambda_asks_about_closed_types() {
    ask(1);
}

#[test]
fn a_constructor_asks_about_closed_types() {
    ask(2);
}

#[test]
fn a_written_head_asks_about_closed_types() {
    ask(3);
}

#[test]
fn a_concept_asks_about_closed_types() {
    ask(4);
}

/// Whether the check of `K<arg>` with the clause `clause` is certified, and
/// whether `K` holds, without and with `-DFLIP`; the same at both levels. A
/// check without a key says that nothing is missing, as a certified one does.
fn concept_of(dir: &Path, types: &str, clause: &str, arg: &str) -> [(bool, bool); 2] {
    let source = format!(
        "template<class> struct Tr {{ using type = int; }};\n#ifdef FLIP\n\
         template<> struct Tr<int> {{ using type = char; }};\n#endif\n{types}\n\
         template<class T> concept K = {clause};\n\
         template<class T> using A = int[K<T> ? 2 : 1];\nA<{arg}> x;\n"
    );
    let [at_22, at_19] = ["22", "19"].map(|level| {
        [false, true].map(|flip| {
            let text = dump(dir, &source, level, flip);
            let head = |of: &str| {
                let start = format!("keys  key={of}@");
                let mut found = text.lines().filter(|l| l.starts_with(&start));
                found.find(|l| l.contains(" rows=")).map(str::to_owned)
            };
            let alias = head("alias:A").unwrap();
            let check = head("sat:K").is_none_or(|k| k.ends_with(" cert=1"));
            let certified = alias.ends_with(" cert=1");
            assert_eq!(certified, check, "{text}");
            (certified, text.contains(" root[0]=int[2]"))
        })
    });
    assert_eq!(at_22, at_19, "{source}");
    at_22
}

/// What a member of a specialization, a function's value and a class without a
/// definition say of a type is not read, so they count.
#[test]
fn what_is_not_read_is_counted() {
    let dir = scratch("constraint-closed-types-counted");
    let member = "template<class T> struct X { enum E : typename Tr<T>::type {}; };";
    let call = "constexpr int f() { return sizeof(typename Tr<int>::type); }\n\
        struct D { int a[f()]; };";
    let conversion = "struct C { constexpr operator int() const {\n\
        return sizeof(typename Tr<int>::type); } };\nconstexpr int v = C();\n\
        struct D { int a[v]; };";
    for (types, clause, arg) in [
        (member, "sizeof(T) == 4", "X<int>::E"),
        (call, "sizeof(T) == 16", "D"),
        (conversion, "sizeof(T) == 16", "D"),
    ] {
        let found = concept_of(&dir, types, clause, arg);
        assert_eq!(found, [(false, true), (false, false)], "{types}\n{clause}");
    }
    let incomplete = concept_of(&dir, "struct D;", "requires { sizeof(T); }", "D");
    assert_eq!(incomplete, [(false, false); 2]);
}

/// Known gap, WP-6056: a type that the clause names itself, and not through an
/// argument, counts nothing. The key does not lead to what the type is made
/// from, and is certified with either answer, as before WP-5645.
#[test]
fn a_type_named_in_the_clause_is_not_counted_yet() {
    let dir = scratch("constraint-closed-types-named");
    let types = "enum G : typename Tr<int>::type {};";
    let found = concept_of(&dir, types, "sizeof(G) == 4 && sizeof(T) > 0", "int");
    assert_eq!(found, [(true, true), (true, false)]);
}

/// Known gap, WP-6079: a clause that asks through a variable template
/// (`same_as` asks `is_same_v`). A specialization of the variable changes the
/// answer, and the key of a closed type is certified with both. For a type
/// that is made from a template the check counts, because what is behind the
/// variable is not read.
#[test]
fn a_variable_template_that_the_clause_asks_is_not_read() {
    let dir = scratch("constraint-closed-types-variable");
    let types = "template<class T, class U> constexpr bool same_v = __is_same(T, U);\n\
        template<class T, class U> concept Same = same_v<T, U>;\n\
        template<class T> struct Y {};\nstruct D : Y<int> {};\nstruct P {};\n\
        #ifdef FLIP\ntemplate<> constexpr bool same_v<D, int> = true;\n\
        template<> constexpr bool same_v<P, int> = true;\n#endif";
    let ask = |arg| concept_of(&dir, types, "Same<T, int>", arg);
    assert_eq!(ask("D"), [(false, false), (false, true)]);
    assert_eq!(ask("P"), [(true, false), (true, true)]);
}

/// `std::_Bit_iterator` has a base made from `std::iterator`. Another
/// definition of that base changes which concepts the iterator satisfies.
#[cfg(target_os = "linux")]
#[test]
fn an_iterator_of_the_library_with_a_template_as_base_is_counted() {
    let dir = scratch("constraint-closed-types-library");
    let source = "#include <bits/stl_iterator_base_types.h>\n#ifdef FLIP\n\
        template<> struct std::iterator<std::random_access_iterator_tag, bool, long, bool *, bool &>\n\
        { typedef bool value_type; typedef long difference_type; };\n#endif\n\
        #include <vector>\n\
        constexpr bool nested = std::__detail::__iter_with_nested_types<std::_Bit_iterator>;\n\
        #ifdef FLIP\nstatic_assert(!nested);\n#else\nstatic_assert(nested);\n#endif\n";
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        for flip in [false, true] {
            let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
                .current_dir(&dir)
                .args(["-std=c++20", "-stdlib=libstdc++", "-w", "-fsyntax-only"])
                .args(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
                .arg(format!("-fclang-compat={level}"))
                .args(flip.then_some("-DFLIP"))
                .arg("a.cpp")
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            if stderr.contains("file not found") && std::env::var_os("KILN_REQUIRE_GCC").is_none() {
                eprintln!("Skipping {level}: libstdc++ headers are unavailable");
                continue;
            }
            assert!(out.status.success(), "level {level}, FLIP {flip}:\n{stderr}");
            let text = String::from_utf8(out.stdout).unwrap();
            let start = "keys  key=sat:std::__detail::__iter_with_nested_types@";
            let mut keys = text.lines().filter(|l| l.starts_with(start) && l.contains(" rows="));
            let key = keys.find(|l| l.contains("<std::_Bit_iterator>")).unwrap();
            assert!(!key.contains(" unaccounted=0 "), "{key}");
            assert!(key.ends_with(" cert=0"), "{key}");
            assert_eq!(key.contains(" unsatisfied "), flip, "{key}");
        }
    }
}
