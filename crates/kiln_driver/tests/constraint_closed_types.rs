//! A class or an enumeration that no template declares can still be made from
//! one (`struct D : Y<int> {}`, `enum G : Tr<int>::type {}`), and then another
//! specialization changes the answer of a constraint about it (spec/ast.md
//! §18.14.4, WP-5645). The arguments of the key do not name it. The key keeps
//! an edge to each class whose definition it read, and that leads to the
//! specialization (WP-5834); where the key read something else, the check
//! counts a miss.
//!
//! `constraint_closed_types.grid` has the questions. Each is a program of its
//! own, compiled with and without `-DFLIP` at levels 22 and 19.
#![forbid(unsafe_code)]

mod record;
mod scratch;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use record::{Record, named, place};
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
    /// `C` with both answers. Where the answers differ, `R` with both, whose
    /// records lead to the difference, and `F` with both that do not; `Q` and
    /// `H` the same of a certificate that only one of the two sides has.
    certified: &'a str,
    /// The same before WP-5645.
    before: &'a str,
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
            let [answers, certified, before, clause, arg] =
                std::array::from_fn(|_| cells.next().unwrap_or_else(|| panic!("{line}")).trim());
            assert_eq!((cells.next(), certified.len()), (None, HEADS.len()), "{line}");
            let mut answers = answers.chars();
            let answers = std::array::from_fn(|_| answers.next().unwrap());
            rows.push(Row { form: name, types, answers, certified, before, clause, arg });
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

/// Whether the record of `A` in `dumps[flip]` leads to what `-DFLIP` changes
/// in `source`: a line of the branch that is compiled, or a template that a
/// specialization there is of. A reader that compares what is recorded sees
/// the change then, and the certificate is right. `file` is what the dump calls
/// the file of `source`, nothing for the main file, and `start` says which keys
/// are asked.
fn leads_to_the_change(
    source: &str,
    file: &str,
    dumps: &[String; 2],
    flip: bool,
    start: impl Fn(&str) -> bool,
) -> bool {
    let mut lines: [HashSet<String>; 2] = Default::default();
    let mut branch = None;
    for (i, line) in source.lines().enumerate() {
        branch = match line {
            "#ifdef FLIP" => Some(true),
            "#else" => branch.map(|b: bool| !b),
            "#endif" => None,
            _ => {
                if let Some(b) = branch {
                    let _ = lines[usize::from(b)].insert((i + 1).to_string());
                }
                branch
            }
        };
    }
    // The line of a place in `file`.
    let line = |at: &str| {
        let at = if file.is_empty() { at } else { at.strip_prefix(file)?.strip_prefix(':')? };
        let line = at.split(':').next()?;
        line.bytes().all(|b| b.is_ascii_digit()).then(|| line.to_owned())
    };
    let specialized: HashSet<&str> = dumps[1]
        .lines()
        .filter(|l| l.contains("  spec-target  "))
        .filter(|l| line(l).is_some_and(|l| lines[1].contains(&l)))
        .flat_map(named)
        .map(place)
        .collect();
    Record::new(&dumps[usize::from(flip)]).reached(start).into_iter().any(|text| {
        text.match_indices('@').any(|(i, _)| {
            let at = &text[i + 1..];
            let end = at.find(|c: char| !c.is_ascii_alphanumeric() && !"_.+-:".contains(c));
            let at = at[..end.unwrap_or(at.len())].trim_end_matches(':');
            line(at).is_some_and(|l| lines[usize::from(flip)].contains(&l))
                || !flip && specialized.contains(at)
        })
    })
}

/// Whether `key` is the one of `A`, which asks the question.
fn of_the_alias(key: &str) -> bool {
    key.starts_with("alias:A@")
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
        let flips = row.answers[0] != row.answers[1];
        for level in ["22", "19"] {
            let (types, arg) = (row.types, row.arg);
            let source = |answer| {
                format!(
                    "{BEFORE}{types}\n{decl}template<class T> using A = int[{asks}];\n\
                     A<{arg}> x;\nstatic_assert(sizeof(x) == {answer} * sizeof(int));\n"
                )
            };
            let dumps = [false, true]
                .map(|flip| dump(&dir, &source(row.answers[usize::from(flip)]), level, flip));
            let source = source('0');
            let found = [false, true].map(|flip| {
                let mut lines = dumps[usize::from(flip)].lines();
                let key =
                    lines.find(|l| l.starts_with("keys  key=alias:A@") && l.contains(" rows="));
                match key.unwrap_or_else(|| panic!("{source}")).ends_with(" cert=1") {
                    false => '-',
                    true if !flips => 'C',
                    true if leads_to_the_change(&source, "", &dumps, flip, of_the_alias) => 'R',
                    true => 'F',
                }
            });
            let letter = match found {
                ['-', '-'] => '-',
                ['C', 'C'] => 'C',
                ['R', 'R'] => 'R',
                ['R', '-'] | ['-', 'R'] => 'Q',
                ['F', 'F'] => 'F',
                ['F', '-'] | ['-', 'F'] => 'H',
                _ => '?',
            };
            if letter != expected {
                let Row { form, clause, arg, .. } = row;
                let found = String::from_iter(found);
                writeln!(wrong, "{form}: {clause} of {arg}, {name}, level {level}: {found}")
                    .unwrap();
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// An abbreviated template, a generic lambda and a constructor are never
/// certified. A question whose answer another specialization changes is
/// certified in a written head or a concept only when the record leads to that
/// specialization, or where a part of the grid names the gap, and it was
/// certified there before as well.
#[test]
fn no_row_expects_a_false_certificate() {
    let rows = rows();
    assert!(rows.len() > 400, "{}", rows.len());
    for Row { form, answers, certified, before, clause, arg, .. } in rows {
        let row = format!("{form}: {clause} of {arg}: {certified}");
        assert!(certified.starts_with("---"), "{row}");
        let flips = answers[0] != answers[1];
        for (now, before) in certified.chars().zip(before.chars()) {
            let fits = match now {
                '-' => true,
                'C' => !flips,
                'R' | 'Q' => flips,
                'F' | 'H' => flips && before == 'F' && form.starts_with("gap WP-"),
                _ => false,
            };
            assert!(fits, "{row}");
        }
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
/// Where the answers differ, the record of a certified side has to lead to
/// what `-DFLIP` changes.
fn concept_of(dir: &Path, types: &str, clause: &str, arg: &str) -> [(bool, bool); 2] {
    verdicts(dir, types, clause, arg, true)
}

/// [`concept_of`], and whether that record leads there.
fn verdicts(dir: &Path, types: &str, clause: &str, arg: &str, leads: bool) -> [(bool, bool); 2] {
    let source = format!(
        "template<class> struct Tr {{ using type = int; }};\n#ifdef FLIP\n\
         template<> struct Tr<int> {{ using type = char; }};\n#endif\n{types}\n\
         template<class T> concept K = {clause};\n\
         template<class T> using A = int[K<T> ? 2 : 1];\nA<{arg}> x;\n"
    );
    let [at_22, at_19] = ["22", "19"].map(|level| {
        let dumps = [false, true].map(|flip| dump(dir, &source, level, flip));
        let answers = [0, 1].map(|flip| {
            let text = &dumps[flip];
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
        });
        for flip in [false, true] {
            let certified = answers[0].1 != answers[1].1 && answers[usize::from(flip)].0;
            if certified {
                let found = leads_to_the_change(&source, "", &dumps, flip, of_the_alias);
                assert_eq!(found, leads, "level {level}, {flip}\n{}", dumps[usize::from(flip)]);
            }
        }
        answers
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
    // The name of a function, which no template can change here.
    let function = "int g(); struct D { char c[1 + !g]; };";
    let function = concept_of(&dir, function, "sizeof(T) == 1", "D");
    assert_eq!(function, [(false, true); 2]);
    let incomplete = concept_of(&dir, "struct D;", "requires { sizeof(T); }", "D");
    assert_eq!(incomplete, [(false, false); 2]);
    // The key of a class that is being defined leads to its definition.
    let source = "template<class T> concept Any = true;\n\
        template<class T> concept K = Any<T> && requires (T *p) { p->i; };\n\
        struct D { int i; char c[1 + K<D>]; };\n";
    for level in ["22", "19"] {
        assert_eq!(found(&dir, source, level, "sat:K"), [[(true, false)], [(true, false)]]);
        let text = dump(&dir, source, level, false);
        assert!(text.contains("key=sat:K@2:27<D> reads-class=D@3:8\n"), "{text}");
    }
}

/// Writes the program of one size.
type Program<'a> = &'a dyn Fn(usize) -> String;

/// The walks stop after a number of steps, and what is left counts. The
/// members of a class are not walked: the key has an edge to the class.
#[test]
fn what_is_too_deep_to_read_is_counted() {
    let dir = scratch("constraint-closed-types-deep");
    let within = |depth: usize, inner: &str| {
        let (open, close, name) =
            ("namespace n { ".repeat(depth), "}".repeat(depth), vec!["n"; depth].join("::"));
        format!("{open}{inner} {close}\nusing namespace {name};\n")
    };
    let size = "template<class V> concept K = Any<V> && sizeof(V) > 0;\nbool a = K<G>;";
    let to_bool = "template<class V> concept K = Any<V> && requires (V p) { bool(p); };";
    let template = "template<class T> struct H {\n\
        template<class V> static int g(V) requires (Any<V> && sizeof(T) == 4); };";
    let around_a_template = |n| within(n, template) + "int a = sizeof(H<int>::g(1));";
    let around_an_enumeration = |n| within(n, "enum G : int {};") + size;
    let around_a_class = |n| within(n, "struct G { int i; };") + size;
    let members = |n| {
        let fields = (0..n).fold(String::new(), |all, i| all + &format!("char c{i}; "));
        format!("struct G {{ {fields} }};\n{size}")
    };
    let pointers = |n| format!("{to_bool}\nbool a = K<int {}>;", "*".repeat(n));
    let bounds = |n| {
        let bounds = "[1]".repeat(n);
        format!("template<class V> concept K = Any<V> && sizeof(V{bounds}) > 0;\nbool a = K<int>;")
    };
    let arguments = |n| {
        let arg = format!("{}int{}", "X<".repeat(n), ">".repeat(n));
        format!("template<class> struct X;\n{to_bool}\nbool a = K<{arg} *>;")
    };
    // The size that is read to its end, and the one that is not.
    let programs: [(Program, usize, usize); 6] = [
        (&around_a_template, 9, 70),
        (&around_an_enumeration, 9, 70),
        (&around_a_class, 9, 70),
        (&pointers, 9, 70),
        (&bounds, 9, 70),
        (&arguments, 5, 12),
    ];
    for (i, (program, few, many)) in programs.into_iter().enumerate() {
        for (n, certified) in [(few, true), (many, false)] {
            let source = format!("template<class T> concept Any = true;\n{}\n", program(n));
            let key = if i == 0 { "n::".repeat(n) + "H<int>::g" } else { "K".to_owned() };
            for level in ["22", "19"] {
                let answers = found(&dir, &source, level, &format!("sat:{key}"));
                assert_eq!(answers, [[(certified, true)], [(certified, true)]], "{source}");
            }
        }
    }
    let source = format!("template<class T> concept Any = true;\n{}\n", members(5000));
    for level in ["22", "19"] {
        assert_eq!(found(&dir, &source, level, "sat:K"), [[(true, true)], [(true, true)]]);
    }
}

/// The `cert=` of the keys that start with `keys  key=` and `of`, at one level
/// without and with `-DFLIP`, and whether each constraint holds.
fn found(dir: &Path, source: &str, level: &str, of: &str) -> [Vec<(bool, bool)>; 2] {
    let start = format!("keys  key={of}@");
    [false, true].map(|flip| {
        let text = dump(dir, source, level, flip);
        let heads = text.lines().filter(|l| l.starts_with(&start) && l.contains(" rows="));
        heads.map(|l| (l.ends_with(" cert=1"), !l.contains(" unsatisfied "))).collect()
    })
}

/// The arguments of a key can hold an open type in other places than an
/// argument of the constraint's own: the type of a constant argument, and the
/// arguments of the classes around the declaration.
#[test]
fn every_argument_that_a_key_names_is_read() {
    let dir = scratch("constraint-closed-types-arguments");
    let before = "template<class> struct Tr { using type = int; };\n#ifdef FLIP\n\
        template<> struct Tr<int> { using type = char; };\n#endif\n\
        enum G : typename Tr<int>::type {};\n\
        char (&ask(int))[1]; char (&ask(char))[2];\n";
    let value = "template<auto N> concept K = requires { requires sizeof(ask(N)) == 1; };\n\
        bool a = K<G{}>;\n";
    let around = "template<class T> struct H {\n\
        static int g(auto u) requires requires (T t) { requires sizeof(ask(t)) == 1; };\n\
        static char g(...); };\nint a[sizeof(H<G>::g(1))];\n";
    // Nothing else in the clause depends on the class around the template.
    let only_around = "template<class> concept Any = true;\ntemplate<class T> struct H {\n\
        template<class V> static int g(V) requires (Any<V> && sizeof(T) == 4);\n\
        static char g(...); };\nint a[sizeof(H<G>::g(1))];\n";
    let sources = [(value, "sat:K"), (around, "sat:H<G>::g"), (only_around, "sat:H<G>::g")];
    for (source, of) in sources {
        for level in ["22", "19"] {
            let answers = found(&dir, &format!("{before}{source}"), level, of);
            assert_eq!(answers, [[(false, true)], [(false, false)]], "{source}{level}");
        }
    }
}

/// The conversion of a pointer to a function or to a member to `int` completes
/// no class that the type of the pointer names, made from a template or not: no
/// definition is read, so the key has no edge and is certified.
#[test]
fn a_pointer_that_leads_to_a_specialization_completes_nothing() {
    let dir = scratch("constraint-closed-types-pointers");
    let before = "template<class T> struct X { T t; }; struct P {};\n\
        template<class T> concept Any = true;\n\
        template<class T> concept K = Any<T> && !__is_convertible(T, int);\n";
    for arg in [
        "void (*)(void (*)(X<int>))",
        "void (*)(void (*)(P))",
        "X<int> P::*",
        "X<int> (P::*)()",
        "P P::*",
    ] {
        for level in ["22", "19"] {
            let source = format!("{before}bool a = K<{arg}>;\n");
            let answers = found(&dir, &source, level, "sat:K");
            assert_eq!(answers, [[(true, true)], [(true, true)]], "{arg} {level}");
            assert!(!dump(&dir, &source, level, false).contains(" reads-class="), "{arg}");
        }
    }
}

/// A type, a variable or an enumerator that the clause names itself, and not
/// through an argument, counts when it is not closed. What else the clause can
/// name is a gap of the grid (WP-6056).
#[test]
fn a_type_named_in_the_clause_is_counted() {
    let dir = scratch("constraint-closed-types-named");
    let types = "template<class T> constexpr int n = sizeof(typename Tr<T>::type);\n\
        enum G : typename Tr<int>::type {}; enum H { h = n<int> };\n\
        constexpr int v = n<int>; struct S { static constexpr int k = n<int>; };\n\
        enum P : int { p = 4 }; constexpr int w = 4; struct Q { int i; };\n\
        template<class T> struct Z { char c; }; struct L { Z<int> f(); int i; };";
    for clause in [
        "sizeof(G) == 4",
        "alignof(G) == 4",
        "sizeof(G &) == 4",
        "alignof(G &) == 4",
        "sizeof(G(1)) == 4",
        "h == 4",
        "v == 4",
        "S::k == 4",
    ] {
        let found = concept_of(&dir, types, &format!("{clause} && sizeof(T) > 0"), "int");
        assert_eq!(found, [(false, true), (false, false)], "{clause}");
    }
    // The size of a class is not read from what its functions return, and
    // whether a type is an enumeration from nothing but its form.
    for clause in
        ["sizeof(P) == 4", "p == 4", "w == 4", "sizeof(Q) == 4", "sizeof(L) == 4", "__is_enum(G)"]
    {
        let found = concept_of(&dir, types, &format!("{clause} && sizeof(T) > 0"), "int");
        assert_eq!(found, [(true, true); 2], "{clause}");
    }
}

/// Known gap, WP-6079, of a concept and a written head: a clause that asks
/// through a variable template (`same_as` asks `is_same_v`). A specialization
/// of the variable changes the answer, and the key of a closed type is
/// certified with both, and leads to neither. For a type that is made from a
/// template the check counts, because what is behind the variable is not read.
#[test]
fn a_variable_template_that_the_clause_asks_is_not_read() {
    let dir = scratch("constraint-closed-types-variable");
    let types = "template<class T, class U> constexpr bool same_v = __is_same(T, U);\n\
        template<class T, class U> concept Same = same_v<T, U>;\n\
        template<class T> struct Y {};\nstruct D : Y<int> {};\nstruct P {};\n\
        #ifdef FLIP\ntemplate<> constexpr bool same_v<D, int> = true;\n\
        template<> constexpr bool same_v<P, int> = true;\n#endif";
    let ask = |arg| verdicts(&dir, types, "Same<T, int>", arg, false);
    assert_eq!(ask("D"), [(false, false), (false, true)]);
    assert_eq!(ask("P"), [(true, false), (true, true)]);
}

/// The value of an enumerator is read when the underlying type is written too,
/// and an enumerator that a template declares is a row of the key, so it does
/// not count.
#[test]
fn an_enumerator_named_in_the_clause_is_read() {
    let dir = scratch("constraint-closed-types-enumerator");
    let ask = |types: &str| concept_of(&dir, types, "e == 4 && sizeof(T) > 0", "int");
    let made = "template<class T> struct Z { static constexpr int v = sizeof(typename Tr<T>::type); };\n\
        enum E : int { e = Z<int>::v };";
    assert_eq!(ask(made), [(false, true), (false, false)]);
    let member = "template<class T> struct X { enum E : int { e = 4 }; };\nusing enum X<int>::E;";
    assert_eq!(ask(member), [(true, true); 2]);
}

/// `decltype` of a constant parameter reads nothing of its class but the type:
/// what a member function returns does not count.
#[test]
fn decltype_of_a_constant_parameter_reads_no_function() {
    let dir = scratch("constraint-closed-types-decltype");
    let source = "template<class T> concept Any = true;\ntemplate<class T> struct Z { char c; };\n\
        struct M { Z<int> f(); int i; };\n\
        template<class T, T N> concept K = Any<T> && sizeof(decltype(N)) > 0;\n\
        bool a = K<M, M{1}>;\n";
    for level in ["22", "19"] {
        assert_eq!(found(&dir, source, level, "sat:K"), [[(true, true)], [(true, true)]]);
    }
}

/// `std::_Bit_iterator` has a base made from `std::iterator`. Another
/// definition of that base changes which concepts the iterator satisfies, and
/// the key of the concept leads to it.
#[cfg(target_os = "linux")]
#[test]
fn an_iterator_of_the_library_leads_to_the_template_of_its_base() {
    let dir = scratch("constraint-closed-types-library");
    let source = "#include <bits/stl_iterator_base_types.h>\n#ifdef FLIP\n\
        template<> struct std::iterator<std::random_access_iterator_tag, bool, long, bool *, bool &>\n\
        { typedef bool value_type; typedef long difference_type; };\n#endif\n\
        #include <vector>\n\
        constexpr bool nested = std::__detail::__iter_with_nested_types<std::_Bit_iterator>;\n\
        #ifdef FLIP\nstatic_assert(!nested);\n#else\nstatic_assert(nested);\n#endif\n";
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    let start = "sat:std::__detail::__iter_with_nested_types@";
    let asked = |key: &str| key.starts_with(start) && key.contains("<std::_Bit_iterator>");
    'levels: for level in ["22", "19"] {
        let mut dumps: [String; 2] = Default::default();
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
                continue 'levels;
            }
            assert!(out.status.success(), "level {level}, FLIP {flip}:\n{stderr}");
            let text = String::from_utf8(out.stdout).unwrap();
            let mut keys = text.lines().filter_map(|l| l.strip_prefix("keys  key="));
            let key = keys.find(|l| asked(l) && l.contains(" rows=")).unwrap();
            // The check that fails counts the operands it did not reach.
            assert!(key.ends_with(if flip { " cert=0" } else { " cert=1" }), "{key}");
            assert_eq!(key.contains(" unsatisfied "), flip, "{key}");
            dumps[usize::from(flip)] = text;
        }
        for flip in [false, true] {
            assert!(leads_to_the_change(source, "", &dumps, flip, asked), "{level}, FLIP {flip}");
        }
    }
}

/// Classes that a reflection made or shaped, `K` asked of `T`, and the same
/// asked by an abbreviated template. `P` is an ordinary class.
const REFLECTED: &str = "#include \"kiln_meta.h\"\n\
    using namespace std::meta;\n\
    template<class> struct Tr { using type = int; };\n\
    template<class T> constexpr int n = 4;\n\
    #ifdef FLIP\n\
    template<> struct Tr<int> { using type = char; };\n\
    template<> constexpr int n<int> = 1;\n\
    #endif\n\
    struct A; struct B; struct C;\n\
    consteval {\n\
      define_aggregate(^^A, {data_member_spec(^^Tr<int>::type, {.name = \"m\"})});\n\
      define_aggregate(^^B, {data_member_spec(n<int> == 4 ? ^^int : ^^char, {.name = \"m\"})});\n\
      define_aggregate(^^C, {data_member_spec(^^char, {.name = \"m\", .alignment = n<int>})});\n\
    }\n\
    struct D { char m[ [: n<int> == 4 ? reflect_constant(4) : reflect_constant(1) :] ]; };\n\
    struct E { [: ^^Tr<int>::type :] m; };\n\
    struct P { int i; };\n\
    template<class> concept Any = true;\n\
    template<class V> concept K = Any<V> && sizeof(V) == 4;\n\
    char (&f(auto u))[2] requires (Any<decltype(u)> && sizeof(decltype(u)) == 4);\n\
    char (&f(...))[1];\n\
    template<class T> T &&DV() noexcept;\n";

/// The dump of what asks about `REFLECTED`, which `before` (options) or the
/// first line of `source` loads. The answers have to be the ones that `flip`
/// gives, and no check of the abbreviated template is certified.
fn reflected(dir: &Path, before: &[&str], source: &str, level: &str, flip: bool) -> String {
    let size = if flip { 1 } else { 2 };
    let mut text = source.to_owned();
    for (class, size) in [("A", size), ("B", size), ("C", size), ("D", size), ("E", size), ("P", 2)]
    {
        writeln!(text, "static_assert(sizeof(int[K<{class}> ? 2 : 1]) == {size} * sizeof(int));")
            .unwrap();
        writeln!(text, "static_assert(sizeof(f(DV<{class}>())) == {size});").unwrap();
    }
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    let out = reflecting(dir, level, flip)
        .args(["-fsyntax-only", "-fkiln-dump-written-refs"])
        .args(before)
        .arg("a.cpp")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{before:?}, level {level}, FLIP {flip}:\n{stderr}");
    let text = String::from_utf8(out.stdout).unwrap();
    let of = |l: &&str| l.starts_with("keys  key=sat:f@") && l.contains(" rows=");
    let found: Vec<&str> = text.lines().filter(of).collect();
    assert_eq!(found.len(), 6, "{before:?}, level {level}, FLIP {flip}:\n{text}");
    assert!(found.iter().all(|l| l.ends_with(" cert=0")), "{before:?}, {level}: {found:?}");
    text
}

/// Checks the keys of `K` in the two dumps of [`reflected`]: a class that
/// `define_aggregate` completes counts. The others are certified, and those
/// whose answer changes lead to the change, which is in `source`, the text of
/// `file`.
fn reflected_is_recorded(source: &str, file: &str, dumps: &[String; 2]) {
    for (class, certified) in
        [("A", false), ("B", false), ("C", false), ("D", true), ("E", true), ("P", true)]
    {
        let end = format!("<{class}>");
        for flip in [false, true] {
            let text = &dumps[usize::from(flip)];
            let start = |l: &str| {
                l.strip_prefix("sat:K@")
                    .and_then(|l| l.split(' ').next()?.strip_suffix(&end))
                    .is_some()
            };
            let mut keys = text.lines().filter_map(|l| l.strip_prefix("keys  key="));
            let key = keys.find(|l| start(l) && l.contains(" rows=")).unwrap();
            assert_eq!(key.ends_with(" cert=1"), certified, "{file} FLIP {flip}: {key}\n{text}");
            if certified && class != "P" {
                let leads = leads_to_the_change(source, file, dumps, flip, start);
                assert!(leads, "{file} {class} FLIP {flip}\n{text}");
            }
        }
    }
}

fn reflecting(dir: &Path, level: &str, flip: bool) -> Command {
    let support = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/support");
    let mut c = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
    c.current_dir(dir)
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++26", "-freflection", "-w"])
        .args(["-I", support, "-fkiln-written-ref-keys"])
        .arg(format!("-fclang-compat={level}"))
        .args(flip.then_some("-DFLIP"));
    c
}

/// What a splice names and what `define_aggregate` adds leave nothing in the
/// class that says how it was chosen, so no class counts as closed where there
/// is a reflection (WP-6098), and each has an edge. The rows and the reads of a
/// class whose definition holds a splice lead to what the splice was computed
/// from. A class that `define_aggregate` completes has none of these: its
/// definition counts (WP-5834). It holds as well where the reflection is in a
/// PCH or in an imported unit.
#[test]
fn a_reflection_leaves_no_class_closed() {
    let dir = scratch("constraint-closed-types-reflection");
    std::fs::write(dir.join("h.h"), REFLECTED).unwrap();
    // The class and what asks about it are exported; the header is not.
    let (header, rest) = REFLECTED.split_once('\n').unwrap();
    let (using, rest) = rest.split_once('\n').unwrap();
    let module = format!("module;\n{header}\nexport module m;\n{using}\nexport {{\n{rest}}}\n");
    std::fs::write(dir.join("m.cppm"), &module).unwrap();
    for level in ["22", "19"] {
        let make = |flip: bool, args: &[&str]| {
            let out = reflecting(&dir, level, flip).args(args).output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{args:?}, level {level}, FLIP {flip}:\n{stderr}");
        };
        let dumps = [false, true].map(|flip| reflected(&dir, &[], REFLECTED, level, flip));
        reflected_is_recorded(REFLECTED, "", &dumps);
        let dumps = [false, true].map(|flip| {
            make(flip, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
            let pch = ["-fkiln-pch-snapshot=load", "-include-pch", "h.pch"];
            reflected(&dir, &pch, "", level, flip)
        });
        reflected_is_recorded(REFLECTED, "h.h", &dumps);
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2", "-fkiln-bmi-image"] {
            let dumps = [false, true].map(|flip| {
                make(flip, &[kind, "--precompile", "m.cppm", "-o", "m.pcm"]);
                let import = [kind, "-fmodule-file=m=m.pcm"];
                reflected(&dir, &import, "import m;\n", level, flip)
            });
            reflected_is_recorded(&module, "m.cppm", &dumps);
        }
    }
}

/// What `K` with the clause `clause` says of a class without anything special,
/// after the lines `before`: whether the check is certified. One without a key
/// says that nothing is missing.
fn plain_class_is_certified(command: &mut Command, dir: &Path, before: &str, clause: &str) -> bool {
    let source = format!(
        "{before}\nstruct P {{ int i; }};\ntemplate<class> concept Any = true;\n\
         template<class V> concept K = {clause};\nstatic_assert(K<P>);\n"
    );
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    let out = command
        .current_dir(dir)
        .args(["-w", "-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg("a.cpp")
        .output()
        .unwrap();
    assert!(out.status.success(), "{before}:\n{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8(out.stdout).unwrap();
    let mut keys = text.lines().filter(|l| l.starts_with("keys  key=sat:K@"));
    let Some(key) = keys.find(|l| l.contains(" rows=")) else { return true };
    let certified = key.ends_with(" rows=0 unaccounted=0 cert=1");
    assert!(certified || key.ends_with(" rows=0 unaccounted=1 cert=0"), "{before}: {key}");
    certified
}

/// A clause that names something, and one that does not.
const CLAUSES: [&str; 2] = ["Any<V> && sizeof(V) == 4", "sizeof(V) == 4"];

/// The rule for reflections is for the whole unit (WP-6098): one `^^int`,
/// which no class is made of, is enough to count for a clause that names
/// nothing. A clause with a name has an edge to the class, so the reflection
/// takes no certificate from it (WP-5834). Nor does the option alone, or C++26
/// without a reflection.
#[test]
fn any_reflection_in_the_unit_counts() {
    let dir = scratch("constraint-closed-types-any-reflection");
    for level in ["22", "19"] {
        for (clause, counts) in CLAUSES.into_iter().zip([false, true]) {
            let ask = |before| {
                let mut kiln = reflecting(&dir, level, false);
                plain_class_is_certified(&mut kiln, &dir, before, clause)
            };
            assert!(ask(""), "level {level}, {clause}");
            assert_eq!(ask("using info = decltype(^^int);"), !counts, "level {level}, {clause}");
        }
    }
}

/// libstdc++ 16's `<type_traits>` writes `decltype(^^int)` where
/// `__cpp_impl_reflection` is defined, as it is at a plain `-std=c++26`: a
/// C++26 unit with that header has no certificate for a class in a clause that
/// names nothing, and a C++23 unit has. Needs g++ 16 (`KILN_GCC`, else `g++-16`) for its headers;
/// without one it is skipped and says so, or fails with `KILN_REQUIRE_GCC=1`.
#[cfg(target_os = "linux")]
#[test]
fn a_header_of_libstdcxx_16_has_a_reflection_in_cxx26() {
    let gcc = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty());
    let gcc = gcc.unwrap_or_else(|| "g++-16".into());
    let ask = |what: &str| {
        let out = Command::new(&gcc).arg(what).output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8(out.stdout).unwrap().trim().to_owned())
    };
    let version = ask("-dumpversion").unwrap_or_default();
    if version.split('.').next() != Some("16") {
        let required = std::env::var_os("KILN_REQUIRE_GCC").is_some_and(|v| v == "1");
        assert!(!required, "KILN_REQUIRE_GCC=1 and {gcc:?} is no g++ 16 ({version:?})");
        eprintln!("skipping: {gcc:?} is no g++ 16 ({version:?}), its headers are needed");
        return;
    }
    let libgcc = ask("-print-libgcc-file-name").unwrap();
    let install = Path::new(&libgcc).parent().unwrap().to_owned();
    let dir = scratch("constraint-closed-types-libstdcxx-16");
    for level in ["22", "19"] {
        for (std, clause, certified) in [
            ("c++26", CLAUSES[0], true),
            ("c++26", CLAUSES[1], false),
            ("c++23", CLAUSES[0], true),
            ("c++23", CLAUSES[1], true),
        ] {
            let mut kiln =
                Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
            kiln.arg(format!("-std={std}"))
                .arg(format!("-fclang-compat={level}"))
                .arg("-stdlib=libstdc++")
                .arg(format!("--gcc-install-dir={}", install.display()));
            let include = "#include <type_traits>";
            let found = plain_class_is_certified(&mut kiln, &dir, include, clause);
            assert_eq!(found, certified, "{std}, level {level}, {clause}");
        }
    }
}
