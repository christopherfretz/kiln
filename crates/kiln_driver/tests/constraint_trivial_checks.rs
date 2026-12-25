//! A constraint check that names nothing and can select nothing gives no key,
//! and the key that asks for it is certified (spec/ast.md §18.14.4). What
//! follows in the unit can change what is known of its types (a default
//! argument, a reflection), but not its answer: the check stays trivial for
//! every later reader, in the unit, after a PCH and after an import (WP-6214).
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

/// What is declared after the check: (name, what `P` has inside, the late
/// declaration).
const LATE: [(&str, &str, &str); 5] = [
    (
        "default argument",
        "void m(int);",
        "constexpr int one() { return 1; }\nvoid P::m(int = one()) {}\n",
    ),
    (
        "friend",
        "friend void g(P, int);",
        "constexpr int one() { return 1; }\nvoid g(P, int = one()) {}\n",
    ),
    ("reflection", "", "constexpr auto r = ^^int;\n"),
    ("splice", "", "[: ^^int :] spliced;\n"),
    (
        "define_aggregate",
        "",
        "#include \"kiln_meta.h\"\nstruct Q;\nconsteval {\n  std::meta::define_aggregate(^^Q, \
         {std::meta::data_member_spec(^^int, {.name = \"m\"})});\n}\n",
    ),
];

/// A satisfied and an unsatisfied check of a concept, and one of a written
/// head. The alias reads the answer.
const ASKED: &str = "template<class T> concept Yes = !__is_abstract(T);\n\
    template<class T> concept No = __is_abstract(T);\n\
    template<class T> requires (!__is_abstract(T)) struct S {};\n\
    template<class T> using A1 = int[Yes<T> ? 2 : 1];\n\
    template<class T> using A2 = int[No<T> ? 2 : 1];\n\
    template<class T> using A3 = S<T>;\n";

fn first(name: &str) -> String {
    format!("extern A1<P> {name}1;\nextern A2<P> {name}2;\nextern A3<P> {name}3;\n")
}

fn kiln(dir: &Path, level: &str, verify: bool, args: &[&str]) -> (String, String) {
    let support = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/support");
    let mut c = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
    c.current_dir(dir)
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++26", "-freflection", "-w", "-v"])
        .args(["-I", support, "-fkiln-written-ref-keys"])
        .arg(format!("-fclang-compat={level}"))
        .args(args);
    if verify {
        c.env("KILN_VERIFY_WRITTEN_REFS", "1");
    } else {
        c.env_remove("KILN_VERIFY_WRITTEN_REFS");
    }
    let out = c.output().unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{args:?}, level {level}, verify {verify}:\n{stderr}");
    (String::from_utf8(out.stdout).unwrap(), stderr)
}

/// The keys of the file `a.cpp`, less their places, sorted: checked by the
/// verifier alone, and again with the dump.
fn keys(dir: &Path, level: &str, before: &[&str], note: &str) -> Vec<String> {
    let (_, notes) = kiln(dir, level, true, &[before, &["-fsyntax-only", "a.cpp"]].concat());
    assert!(notes.contains(note), "{before:?}: {notes}");
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "a.cpp"];
    let (text, _) = kiln(dir, level, false, &[before, &dump].concat());
    let mut found: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("keys  key="))
        .filter(|l| l.contains(" rows=") && l.contains("<P>"))
        .map(|l| {
            let (name, rest) = l.split_once('@').unwrap();
            format!("{name}{}", &rest[rest.find('<').unwrap()..])
        })
        .collect();
    found.sort();
    found
}

const CERTIFIED: [&str; 3] = [
    "alias:A1<P> rows=0 unaccounted=0 cert=1",
    "alias:A2<P> rows=0 unaccounted=0 cert=1",
    "alias:A3<P> rows=0 unaccounted=0 cert=1",
];
const COUNTED: [&str; 6] = [
    "alias:A1<P> rows=0 unaccounted=0 cert=0",
    "alias:A2<P> rows=0 unaccounted=0 cert=0",
    "alias:A3<P> rows=0 unaccounted=0 cert=0",
    "sat:No<P> rows=0 unaccounted=1 unsatisfied cert=0",
    "sat:S<P> rows=0 unaccounted=1 cert=0",
    "sat:Yes<P> rows=0 unaccounted=1 cert=0",
];

/// Writes the unit `made`, then `rest`, as text, as a PCH and as a module that
/// `rest` loads (replayed with either kind, or from its image), and returns
/// the keys of each. The middle part of `made` is not exported (a member that
/// is defined out of its class cannot be).
fn carried(
    dir: &Path,
    level: &str,
    made: [&str; 3],
    rest: &str,
) -> Vec<(&'static str, Vec<String>)> {
    let write = |name: &str, text: String| std::fs::write(dir.join(name), text).unwrap();
    let all = made.concat();
    write("a.cpp", format!("{all}{rest}"));
    let mut found = vec![("text", keys(dir, level, &[], ""))];
    write("h.h", all);
    write("a.cpp", rest.to_owned());
    kiln(dir, level, false, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
    let pch = ["-fkiln-pch-snapshot=load", "-include-pch", "h.pch"];
    found.push(("PCH", keys(dir, level, &pch, "snapshot matches; restoring it")));
    let [first, late, last] = made;
    let c = "extern \"C++\" {\n";
    write(
        "m.cppm",
        format!("export module m;\nexport {c}{first}}}\n{c}{late}}}\nexport {c}{last}}}\n"),
    );
    write("a.cpp", format!("import m;\n{rest}"));
    for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2", "-fkiln-bmi-image"] {
        let args = [kind, "--precompile", "m.cppm", "-o", "m.pcm"];
        let (_, notes) = kiln(dir, level, false, &args);
        // A module with a reflection value, a dependent name in an alias
        // (`int[v<T>]`), a specialization of a member (`H<D>::k`) or a
        // partial specialization in another linkage block than its template
        // has no image and is replayed.
        let none = [
            "a dependent written name",
            "an explicit specialization of a member",
            "an internal image inconsistency",
        ];
        let none = none.iter().any(|w| notes.contains(&format!("no declaration image: {w}")));
        let image = kind == "-fkiln-bmi-image" && !made.concat().contains("= ^^") && !none;
        assert_eq!(notes.contains("with a declaration image"), image, "{notes}");
        let route = if image { "imported 'm' from its declaration image" } else { "" };
        let carrier = if none { "module without an image" } else { kind };
        found.push((carrier, keys(dir, level, &[kind, "-fmodule-file=m=m.pcm"], route)));
    }
    found
}

/// Checks made before a late declaration are trivial, with and without the
/// same checks after it; checks made only after it count. The keys are the
/// same however the first part reaches the second.
#[test]
fn a_check_keeps_its_answer_when_a_declaration_follows() {
    let dir = scratch("constraint-trivial-checks-late");
    for (name, inside, late) in LATE {
        let made = format!("struct P {{ int i; {inside} }};\n{ASKED}");
        let (before, after) = (first("x"), first("y"));
        for level in ["22", "19"] {
            for (made, rest, expected) in [
                (format!("{made}{before}"), late.to_owned(), &CERTIFIED[..]),
                (format!("{made}{before}"), format!("{late}{after}"), &CERTIFIED[..]),
                (made.clone(), format!("{before}{late}{after}"), &CERTIFIED[..]),
                (made.clone(), format!("{late}{after}"), &COUNTED[..]),
            ] {
                for (carrier, found) in carried(&dir, level, [&made, "", ""], &rest) {
                    assert_eq!(found, expected, "{name}, level {level}, {carrier}:\n{rest}");
                }
            }
        }
    }
}

/// The certificate does not hang on the verifier, which the dump turns on:
/// check, late declaration and repeat are all in a unit that is built with
/// the keys alone, and are read from what it stored.
#[test]
fn a_repeated_check_keeps_the_certificate_without_the_verifier() {
    let dir = scratch("constraint-trivial-checks-repeat");
    for (name, inside, late) in &LATE[..4] {
        let made = format!("struct P {{ int i; {inside} }};\n{ASKED}{}", first("x"));
        let again = first("y");
        for level in ["22", "19"] {
            for (carrier, found) in carried(&dir, level, [&made, late, &again], "") {
                assert_eq!(found, CERTIFIED, "{name}, level {level}, {carrier}");
            }
        }
    }
}

/// A trivial check of one entity says nothing of another with the same
/// clause and arguments: another template, a partial specialization, or a
/// member template of another specialization. A redeclaration is the same
/// entity.
#[test]
fn a_kept_answer_is_of_one_entity() {
    let dir = scratch("constraint-trivial-checks-entity");
    let (_, inside, late) = LATE[0];
    let source = format!(
        "struct P {{ int i; {inside} }};\n\
         template<class T> requires (!__is_abstract(T)) struct S;\n\
         template<class T> requires (!__is_abstract(T)) struct S2 {{}};\n\
         template<class T> struct V {{}};\n\
         template<class T> requires (!__is_abstract(T)) struct V<T> {{}};\n\
         template<class U> struct O {{\n\
           template<class T> requires (!__is_abstract(T) && sizeof(U) == 4) struct I {{}};\n}};\n\
         template<class T> using A1 = S<T>; template<class T> using A2 = S2<T>;\n\
         template<class T> using A3 = decltype(V<T>());\n\
         template<class T> using A4 = O<int>::I<T>; template<class T> using A5 = O<float>::I<T>;\n\
         extern A1<P> a; extern A4<P> d;\n{late}\
         template<class T> requires (!__is_abstract(T)) struct S {{}};\n\
         extern A1<P> aa; extern A2<P> b; extern A3<P> c; extern A4<P> dd; extern A5<P> e;\n"
    );
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    for level in ["22", "19"] {
        let found = keys(&dir, level, &[], "");
        let certified: Vec<bool> = (1..=5)
            .map(|n| {
                let name = format!("alias:A{n}<P> ");
                let mut keys = found.iter().filter(|k| k.starts_with(&name));
                keys.next().unwrap_or_else(|| panic!("{name}: {found:#?}")).ends_with(" cert=1")
            })
            .collect();
        assert_eq!(certified, [true, false, false, true, false], "level {level}: {found:#?}");
    }
}

/// Two modules make the same check, one of them after the late declaration.
/// The order of the imports decides, as it does in one text. (An image has
/// no say here: it cannot hold a check of another module's entities, and one
/// that declares the same entities again is replayed.)
#[test]
fn two_modules_with_the_same_check() {
    let dir = scratch("constraint-trivial-checks-modules");
    let (_, inside, late) = LATE[0];
    std::fs::write(
        dir.join("h.h"),
        format!("#pragma once\nstruct P {{ int i; {inside} }};\n{ASKED}"),
    )
    .unwrap();
    std::fs::write(
        dir.join("late.h"),
        format!("#pragma once\n{}", late.replace("\nvoid", "\ninline void")),
    )
    .unwrap();
    let names = "export using ::P; export using ::A1; export using ::A2; export using ::A3;\n\
        export using ::one;\n";
    let unit = |name: &str, before: &str| {
        let text = format!(
            "module;\n#include \"h.h\"\n{before}#include \"late.h\"\nexport module {name};\n{names}\
             export extern A1<P> {name}1; export extern A2<P> {name}2; export extern A3<P> {name}3;\n"
        );
        std::fs::write(dir.join(format!("{name}.cppm")), text).unwrap();
    };
    unit("early", &first("x"));
    unit("again", &first("z"));
    unit("later", "");
    let uses = "extern A1<P> u1; extern A2<P> u2; extern A3<P> u3;\n";
    for level in ["22", "19"] {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2", "-fkiln-bmi-image"] {
            for name in ["early", "again", "later"] {
                let (source, pcm) = (format!("{name}.cppm"), format!("{name}.pcm"));
                kiln(&dir, level, false, &[kind, "--precompile", &source, "-o", &pcm]);
            }
            let both = |names: [&str; 2]| {
                let text = format!("import {};\nimport {};\n{uses}", names[0], names[1]);
                std::fs::write(dir.join("a.cpp"), text).unwrap();
                let files = names.map(|n| format!("-fmodule-file={n}={n}.pcm"));
                keys(&dir, level, &[kind, &files[0], &files[1]], "")
            };
            assert_eq!(both(["early", "again"]), CERTIFIED, "level {level}, {kind}");
            assert_eq!(both(["early", "later"]), CERTIFIED, "level {level}, {kind}");
            assert_eq!(both(["later", "early"]), COUNTED, "level {level}, {kind}");
        }
    }
}

/// An image from a version before the list is refused: the module is
/// replayed, and its checks are made again. (The PCH: `section_header` in
/// `pch_snapshot.rs`.)
#[test]
fn an_image_without_the_list_is_replayed() {
    use kiln_pp::bmi;
    let dir = scratch("constraint-trivial-checks-version");
    let (_, inside, late) = LATE[0];
    let made = format!("struct P {{ int i; {inside} }};\n{ASKED}{}", first("x"));
    carried(&dir, "22", [&made, "", ""], &format!("{late}{}", first("y")));
    let version = kiln_sema::MODULE_IMAGE_VERSION;
    let before = version - 1;
    let mut file = bmi::read_file(&dir.join("m.pcm")).unwrap();
    let image = file.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
    assert_eq!(image.bytes[..4], version.to_le_bytes());
    image.bytes[..4].copy_from_slice(&before.to_le_bytes());
    std::fs::write(dir.join("older.pcm"), bmi::write(&file)).unwrap();
    let note =
        format!("replayed 'm': its declaration image version is {before}, expected {version}");
    let args = ["-fkiln-bmi-image", "-fmodule-file=m=older.pcm"];
    assert_eq!(keys(&dir, "22", &args, &note), CERTIFIED);
}

/// Declarations with a check in them, up to an alias `A` that asks for it,
/// and a declaration that follows. The check of what follows counts (`D` is
/// made from a template, and so is `G`), which sets the bit of the template's
/// heads.
const HEADS: [(&str, &str, &str); 12] = [
    (
        "class",
        "template<class T> requires (!__is_abstract(T)) struct H {};\n\
         template<class T> using A = H<T>;\n",
        "template<> struct H<D> {};\n",
    ),
    (
        "class, enumeration",
        "template<class T> requires (!__is_abstract(T)) struct H {};\n\
         template<class T> using A = H<T>;\n",
        "template<> struct H<G> {};\n",
    ),
    (
        "class, size",
        "template<class T> requires (sizeof(T) == 4) struct H { T t; };\n\
         template<class T> using A = H<T>;\n",
        "template<> struct H<D> {};\n",
    ),
    (
        "class, concept",
        "template<class T> concept K = !__is_abstract(T);\n\
         template<K T> struct H {};\n\
         template<class T> using A = H<T>;\n",
        "template<> struct H<D> {};\n",
    ),
    (
        "class, default argument",
        "template<class T, class U> requires (!__is_abstract(T)) struct H {};\n\
         template<class T> using A = H<T, int>;\n",
        "template<class T, class U = int[C<D>]> requires (!__is_abstract(T)) struct H;\n",
    ),
    (
        "function",
        "template<class T> requires (!__is_abstract(T)) int f(T) { return 1; }\n\
         template<class T> using A = decltype(f(T()));\n",
        "template<> int f(D) { return 2; }\n",
    ),
    (
        "variable",
        "template<class T> requires (!__is_abstract(T)) constexpr int v = 1;\n\
         template<class T> using A = int[v<T>];\n",
        "template<> constexpr int v<D> = 2;\n",
    ),
    (
        "variable, size",
        "template<class T> requires (sizeof(T) > 0) constexpr int v = 1;\n\
         template<class T> using A = int[v<T>];\n",
        "template<> constexpr int v<D> = 2;\n",
    ),
    (
        "member template",
        "struct O { template<class T> requires (!__is_abstract(T)) struct I {}; };\n\
         template<class T> using A = O::I<T>;\n",
        "template<> struct O::I<D> {};\n",
    ),
    (
        "member",
        "template<class T> requires (!__is_abstract(T)) struct H { static int k; };\n\
         template<class T> using A = H<T>;\n",
        "template<> int H<D>::k = 1;\n",
    ),
    (
        "two uses in one alias",
        "template<class T> requires (!__is_abstract(T)) struct H {};\n\
         template<class T> requires (sizeof(T) == 4) struct H2 {};\n\
         template<class A, class B> struct Two {};\n\
         template<class T> using A = Two<H<T>, H2<T>>;\n",
        "template<> struct H<D> {};\ntemplate<> struct H2<D> {};\n",
    ),
    (
        "partial specialization",
        "template<class T> requires (!__is_abstract(T)) struct H {};\n\
         template<class T> using A = H<T>;\n",
        "template<class T> requires (!__is_abstract(D)) struct H<T *> {};\n",
    ),
];

/// What [`HEADS`] stand on.
const TYPES: &str = "template<class> struct Y {};\n\
    template<class> struct Tr { using type = int; };\n\
    struct P { int i; };\nstruct D : Y<int> { int i; };\nenum G : Tr<int>::type {};\n\
    template<class T> constexpr int C = sizeof(T);\n";

/// An explicit specialization, another redeclaration of the template or a
/// partial specialization has a check of its own, which can count. It is no
/// part of a check that was made before: the keys are those of the unit
/// without it.
#[test]
fn a_check_keeps_its_answer_when_a_specialization_follows() {
    let dir = scratch("constraint-trivial-checks-heads");
    for (name, heads, late) in HEADS {
        let made = format!("{TYPES}{heads}");
        let (before, after) = ("extern A<P> x;\n", "extern A<P> y;\n");
        for level in ["22", "19"] {
            std::fs::write(dir.join("a.cpp"), format!("{made}{before}{after}")).unwrap();
            let expected = keys(&dir, level, &[], "");
            let alias = expected.iter().find(|k| k.starts_with("alias:A<P> "));
            assert!(alias.is_some_and(|k| k.ends_with(" cert=1")), "{name}: {expected:#?}");
            // An image leaves out the key of a clause that names a concept.
            // The alias counts it until the importer asks the check itself.
            let has_key = expected.iter().any(|k| k.starts_with("sat:"));
            let not_asked = |carrier: &str, rest: &str| {
                has_key && carrier == "-fkiln-bmi-image" && !rest.contains("A<P>")
            };
            for (made, rest) in [
                (format!("{made}{before}"), late.to_owned()),
                (format!("{made}{before}"), format!("{late}{after}")),
                (made.clone(), format!("{before}{late}{after}")),
            ] {
                let all = carried(&dir, level, [&made, "", ""], &rest);
                assert!(
                    !name.starts_with("class") || all.iter().any(|a| a.0 == "-fkiln-bmi-image"),
                    "{name}: no image"
                );
                for (carrier, found) in all {
                    if !not_asked(carrier, &rest) {
                        assert_eq!(found, expected, "{name}, level {level}, {carrier}:\n{rest}");
                    }
                }
            }
            // All of it in the carrier.
            let all = [&format!("{made}{before}"), late, after];
            for (carrier, found) in carried(&dir, level, all, "") {
                if !not_asked(carrier, "") {
                    assert_eq!(found, expected, "{name}, level {level}, {carrier}, carried");
                }
            }
        }
    }
}

/// A check made while a check in the template's own heads waits for the end of
/// the unit (`p(n::Tag{})` finds `n::f` only later): the check of `H<int[v]>`
/// can still count, so the check of `H<P>` before it is settled gives a key
/// that counts with it. Nothing is written down as trivial then.
#[test]
fn a_check_under_an_open_head_keeps_no_answer() {
    let dir = scratch("constraint-trivial-checks-open-head");
    let made = "struct P { int i; };\nnamespace n { struct Tag {}; }\n\
        template<class T> auto p(T t) -> decltype(f(t), 0) { return 0; }\n\
        constexpr long p(...) { return 1; }\nconstexpr long v = p(n::Tag{});\n\
        template<class T> requires (!__is_abstract(T)) struct H {};\n\
        template<> struct H<int[v]> {};\ntemplate<class T> using A = H<T>;\n\
        template<class T> using B = H<T>;\nextern A<P> x;\n";
    let late = "namespace n { int f(Tag); }\n";
    let after = "long y = p(n::Tag{});\nextern B<P> z;\n";
    let counted = [
        "alias:A<P> rows=0 unaccounted=1 cert=0",
        "alias:B<P> rows=0 unaccounted=1 cert=0",
        "sat:H<P> rows=0 unaccounted=1 cert=0",
    ];
    let certified = [
        "alias:A<P> rows=0 unaccounted=0 cert=1",
        "alias:B<P> rows=0 unaccounted=0 cert=1",
        "sat:H<P> rows=0 unaccounted=0 cert=1",
    ];
    for level in ["22", "19"] {
        for (late, expected) in [(late, counted), ("", certified)] {
            std::fs::write(dir.join("a.cpp"), format!("{made}{late}{after}")).unwrap();
            assert_eq!(keys(&dir, level, &[], ""), expected, "level {level}, {late:?}");
            // In a PCH, before and after the end of the prefix.
            for (made, rest) in [
                (made.to_owned(), format!("{late}{after}")),
                (format!("{made}{late}{after}"), String::new()),
            ] {
                std::fs::write(dir.join("h.h"), made).unwrap();
                std::fs::write(dir.join("a.cpp"), &rest).unwrap();
                kiln(&dir, level, false, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
                let pch = ["-fkiln-pch-snapshot=load", "-include-pch", "h.pch"];
                let found = keys(&dir, level, &pch, "snapshot matches; restoring it");
                assert_eq!(found, expected, "level {level}, PCH, {late:?}, rest {rest:?}");
            }
        }
    }
}

/// Checks that name something, so that they have a key: the entity `H` and
/// what the alias reads. An image cannot carry the key of a clause that names
/// a concept or a member of a specialization, and the importer makes it again.
const NAMING: [(&str, &str, &str); 9] = [
    ("type constraint on a pack, two", "template<K... T> struct H {};\n", "H<T, T>"),
    ("type constraint on a pack, one", "template<K... T> struct H {};\n", "H<T>"),
    ("fold, two", "template<class... T> requires (K<T> && ...) struct H {};\n", "H<T, T>"),
    ("fold, one", "template<class... T> requires (K<T> && ...) struct H {};\n", "H<T>"),
    ("fold over ||, two", "template<class... T> requires (K<T> || ...) struct H {};\n", "H<T, T>"),
    ("fold over ||, one", "template<class... T> requires (K<T> || ...) struct H {};\n", "H<T>"),
    (
        "fold in a concept",
        "template<class... T> concept J = (K<T> && ...);\n\
         template<class T> requires J<T, T> struct H {};\n",
        "H<T>",
    ),
    ("member", "template<class T> requires (Tr<T>::v == 1) struct H {};\n", "H<T>"),
    (
        "member and a trait",
        "template<class T> requires (Tr<T>::v == 1 && !__is_abstract(T)) struct H {};\n",
        "H<T>",
    ),
];

/// A specialization whose array bound calls a function that substitution alone
/// chose: its own check counts, and the bit of the template waits for the end
/// of the unit. A module with it can still have an image.
const OPEN: &str = "struct Tag;\n\
    template<class T> constexpr int p(T *, typename T::type * = 0) { return 0; }\n\
    constexpr long p(...) { return 1; }\nconstexpr long v = p((Tag *)0);\n\
    template<> struct H<int[v]> {};\n";

/// (name, clause, what the module and the importer have before their use).
/// - Judged, then open: the answer that the image carries is asked before the
///   waiting bit, so the importer's second check gives no key.
/// - Open, then judged: the check has a key in the module and names nothing.
///   The importer has the key too, read from the image or, where the image
///   cannot carry the clause, made again. It is not taken for a trivial check.
const OPEN_HEADS: [(&str, &str, &str, &str); 3] = [
    ("judged, then open", "!__is_abstract(T)", "", OPEN),
    ("open, then judged", "!__is_abstract(T)", OPEN, ""),
    ("open, then judged, key left out", "!__is_same(T, void) && requires { sizeof(T); }", OPEN, ""),
];

#[test]
fn an_open_head_and_a_check_read_from_a_real_image() {
    let dir = scratch("constraint-trivial-checks-open-image");
    for (name, clause, before, after) in OPEN_HEADS {
        let made = format!(
            "struct P {{ int i; }};\ntemplate<class T> requires ({clause}) struct H {{}};\n\
             template<class T> using A = H<T>;\ntemplate<class T> using B = H<T>;\n\
             {before}extern A<P> *x;\n"
        );
        let rest = format!("{after}extern A<P> *a;\nextern B<P> *b;\n");
        for level in ["22", "19"] {
            std::fs::write(dir.join("a.cpp"), format!("{made}{rest}")).unwrap();
            let expected = keys(&dir, level, &[], "");
            let has_key = expected.iter().any(|k| k.starts_with("sat:H<P> "));
            assert_eq!(has_key, !before.is_empty(), "{name}: {expected:#?}");
            assert!(expected.iter().all(|k| k.ends_with(" cert=1")), "{name}: {expected:#?}");
            let all = carried(&dir, level, [&made, "", ""], &rest);
            // Read from the image, not replayed: `carried` asserts the notes.
            assert!(all.iter().any(|a| a.0 == "-fkiln-bmi-image"), "{name}: no image");
            for (carrier, found) in all {
                assert_eq!(found, expected, "{name}, level {level}, {carrier}");
            }
        }
    }
}

/// A key that an image leaves out is made again by the importer. The check was
/// complete in the module, and a declaration that follows it there changes
/// nothing: the keys are those of the text.
#[test]
fn a_check_that_names_something_keeps_its_answer_in_an_importer() {
    let dir = scratch("constraint-trivial-checks-naming");
    for (name, head, used) in NAMING {
        let made = format!(
            "struct P {{ int i; void m(int); }};\ntemplate<class T> concept K = !__is_abstract(T);\n\
             template<class T> struct Tr {{ static constexpr int v = 1; }};\n{head}\
             template<class T> using A = {used};\ntemplate<class T> using B = {used};\n"
        );
        let late = "constexpr int one() { return 1; }\ninline void P::m(int = one()) {}\n";
        for level in ["22", "19"] {
            std::fs::write(dir.join("a.cpp"), format!("{made}extern A<P> x;\nextern B<P> y;\n"))
                .unwrap();
            let expected = keys(&dir, level, &[], "");
            let aliases: Vec<_> = expected.iter().filter(|k| k.starts_with("alias:")).collect();
            assert_eq!(aliases.len(), 2, "{name}: {expected:#?}");
            assert!(aliases.iter().all(|k| k.ends_with(" cert=1")), "{name}: {expected:#?}");
            let made = format!("{made}extern A<P> x;\n");
            let all = carried(&dir, level, [&made, "", ""], &format!("{late}extern B<P> y;\n"));
            assert!(all.iter().any(|a| a.0 == "-fkiln-bmi-image"), "{name}: no image");
            for (carrier, found) in all {
                assert_eq!(found, expected, "{name}, level {level}, {carrier}");
            }
        }
    }
}

/// A check that the module judged reads a class again in the importer, where a
/// later declaration has left the class not closed. The checks of `H` and of
/// `K` keep their answer, and so does what asks for them (WP-6366). A check
/// that reads a class made from a template counts before and after, and so does
/// one that selects a function and names nothing. In the last row only the
/// class that `++` completes counts. The key of `H` is left out of the image,
/// and the importer must not take a check that counted for one that keeps its
/// answer. (base of `P`, argument, clause, the aliases that are certified)
const READ_AGAIN: [(&str, &str, &str, &str); 5] = [
    ("", "P", "!__is_abstract(T)", "ABCD"),
    ("", "P", "!__is_constructible(T, int, int, int)", "BD"),
    (": Q<int>", "P", "!__is_empty(T)", ""),
    (": Q<int>", "P", "!__is_abstract(T)", ""),
    ("", "Q<int>", "requires { ++*(T **)0; }", ""),
];

#[test]
fn a_judged_check_counts_no_class_when_it_is_made_again() {
    let dir = scratch("constraint-trivial-checks-read-again");
    for (base, on, clause, certified) in READ_AGAIN {
        let made = format!(
            "template<class> struct Q {{ int x; }};\n\
             struct P {base} {{ int i; void m(int); }};\n\
             template<class T> struct Tr {{ static constexpr int v = 1; }};\n\
             template<class T> concept K = {clause};\n\
             template<class T> requires (Tr<T>::v == 1 && {clause}) struct H {{}};\n\
             template<class T> using A = int[K<T> ? 2 : 1];\ntemplate<class T> using B = H<T>;\n\
             template<class T> using C = int[K<T> ? 2 : 1];\ntemplate<class T> using D = H<T>;\n\
             extern A<{on}> a;\nextern B<{on}> b;\n"
        );
        let late = format!(
            "constexpr int one() {{ return 1; }}\ninline void P::m(int = one()) {{}}\n\
             extern C<{on}> c;\nextern D<{on}> d;\n"
        );
        for level in ["22", "19"] {
            let all = carried(&dir, level, [&made, "", ""], &late);
            assert!(all.iter().any(|a| a.0 == "-fkiln-bmi-image"), "{clause}: no image");
            for (carrier, found) in all {
                let aliases = found.iter().filter_map(|k| k.strip_prefix("alias:"));
                let (yes, no): (Vec<_>, Vec<_>) = aliases.partition(|k| k.ends_with(" cert=1"));
                assert_eq!(yes.len() + no.len(), 4, "{clause}, level {level}, {carrier}");
                let yes: String = yes.iter().map(|k| &k[..1]).collect();
                assert_eq!(yes, certified, "{clause}, level {level}, {carrier}: {found:#?}");
            }
        }
    }
}

/// The aliases, and the checks of `H`, `J`, `K` and `S`, of `a.cpp` with their
/// accounts, sorted.
fn all_keys(dir: &Path, args: &[&str]) -> Vec<String> {
    kiln(dir, "22", true, &[args, &["-fsyntax-only", "a.cpp"]].concat());
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "a.cpp"];
    let (text, _) = kiln(dir, "22", false, &[args, &dump].concat());
    let mut found: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("keys  key="))
        .filter(|l| l.contains(" rows="))
        .filter(|l| ["alias:", "sat:"].iter().any(|k| l.starts_with(k)))
        .map(|l| {
            let (name, rest) = l.split_once('@').unwrap();
            format!("{name}{}", &rest[rest.find('<').unwrap()..])
        })
        .collect();
    found.sort();
    found
}

/// An answer that a module kept is that of one check, and never makes a check
/// trivial that names something: what the importer specializes or completes is
/// still a miss, or a row, of every check that reads it and was not made in
/// the module.
#[test]
fn an_importer_judges_the_checks_the_module_did_not_make() {
    let dir = scratch("constraint-trivial-checks-importer");
    let made = "struct P { int i; };\nstruct Z;\n\
        template<class T> struct Tr { static constexpr int v = 1; };\n\
        template<class T> concept K = Tr<T>::v == 1;\n\
        template<class... T> requires (K<T> && ...) struct H {};\n\
        template<class T> requires (!__is_abstract(T)) struct S {};\n\
        template<class T> using A = H<T, T>;\ntemplate<class T> using B = S<T>;\n\
        extern A<P> x1;\nextern B<P> x2;\n";
    // The importer's own check reads the specialization; the kept one of `P`
    // does not stand for it.
    let late = "template<class> struct Y { int y; };\nstruct Z : Y<int> {};\n\
        template<> struct Tr<Z> { static constexpr int v = 1 + 0; };\n";
    let after = "extern A<Z> y1;\nextern B<Z> y2;\nextern A<P> y3;\nextern B<P> y4;\n";
    std::fs::write(dir.join("a.cpp"), format!("{made}{late}{after}")).unwrap();
    let expected = all_keys(&dir, &[]);
    let cert = |key: &str| {
        let found = expected.iter().find(|k| k.starts_with(key));
        found.unwrap_or_else(|| panic!("{key}: {expected:#?}")).ends_with(" cert=1")
    };
    // `Z` is made from a template: its trivial-looking check counts.
    assert!(!cert("sat:S<Z> ") && !cert("alias:B<Z> "), "{expected:#?}");
    assert!(cert("alias:A<P> ") && cert("alias:B<P> "), "{expected:#?}");
    std::fs::write(
        dir.join("m.cppm"),
        format!("export module m;\nexport extern \"C++\" {{\n{made}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("a.cpp"), format!("import m;\n{late}{after}")).unwrap();
    let image = "-fkiln-bmi-image";
    let (_, notes) = kiln(&dir, "22", false, &[image, "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert!(notes.contains("with a declaration image"), "{notes}");
    assert_eq!(all_keys(&dir, &[image, "-fmodule-file=m=m.pcm"]), expected);
}

/// The same check in the module and in the importer, where something that its
/// clause names has changed in between: a function that is found by argument
/// type, a default argument that makes a call valid, a class that is completed.
/// (name, clause, what follows, argument, bound of the array). The answer and
/// the certificate are those of one text.
const CHANGED: [(&str, &str, &str, &str, u32); 6] = [
    ("function", "requires (T t) { f(t); }", "namespace n { int f(N); }\n", "n::N", 1),
    ("default argument", "requires (T t) { t.m(); }", "inline void P::m(int = one()) {}\n", "P", 1),
    (
        "default argument, negated",
        "!requires (T t) { t.m(); }",
        "inline void P::m(int = one()) {}\n",
        "P",
        2,
    ),
    ("completed from a template", "requires { sizeof(T); }", "struct Z : Y<int> {};\n", "Z", 1),
    ("completed, trait", "Tr<T>::v == 1", "struct Z : Y<int> {};\n", "Z", 2),
    (
        "specialization of a trait that is not asked",
        "true || Tr<T>::v == 1",
        "template<> struct Tr<P> { static constexpr int v = 2; };\n",
        "P",
        2,
    ),
];

///
/// The number of misses is compared as "none" or "some": the importer makes the
/// key of `K<Z>` when `Z` is complete, so it lacks the miss for the operand that
/// the text skipped (§18.14.15), and has the one for the type `Z` is made from.
#[test]
fn a_change_in_the_importer_gives_no_certificate_that_the_text_has_not() {
    let some = |keys: Vec<String>| -> Vec<String> {
        let one = |k: &String| {
            let (name, rest) = k.split_once(" unaccounted=").unwrap();
            let (n, rest) = rest.split_once(' ').unwrap();
            format!("{name} unaccounted={} {rest}", if n == "0" { "none" } else { "some" })
        };
        keys.iter().map(one).collect()
    };
    let dir = scratch("constraint-trivial-checks-changed");
    for (name, clause, late, arg, bound) in CHANGED {
        for (concept, used) in [
            (String::new(), "K<T>"),
            ("template<class... T> concept J = (K<T> && ...);\n".to_owned(), "J<T, T>"),
        ] {
            let made = format!(
                "struct P {{ int i; void m(int); }};\nstruct Z;\n\
                 template<class> struct Y {{ int y; }};\n\
                 template<class T> struct Tr {{ static constexpr int v = 1; }};\n\
                 constexpr int one() {{ return 1; }}\nnamespace n {{ struct N {{}}; }}\n\
                 template<class T> concept K = {clause};\n{concept}\
                 template<class T> using A = int[{used} ? 2 : 1];\n\
                 template<class T> using B = int[{used} ? 2 : 1];\nextern A<{arg}> x;\n"
            );
            let rest =
                format!("{late}extern B<{arg}> y;\nextern int y[{bound}];\nextern A<{arg}> z;\n");
            std::fs::write(dir.join("a.cpp"), format!("{made}{rest}")).unwrap();
            let expected = some(all_keys(&dir, &[]));
            assert!(expected.iter().filter(|k| k.starts_with("alias:")).count() == 2, "{name}");
            std::fs::write(
                dir.join("m.cppm"),
                format!("export module m;\nexport extern \"C++\" {{\n{made}}}\n"),
            )
            .unwrap();
            std::fs::write(dir.join("a.cpp"), format!("import m;\n{rest}")).unwrap();
            let image = "-fkiln-bmi-image";
            kiln(&dir, "22", false, &[image, "--precompile", "m.cppm", "-o", "m.pcm"]);
            let found = some(all_keys(&dir, &[image, "-fmodule-file=m=m.pcm"]));
            assert_eq!(found, expected, "{name}, {used}");
        }
    }
}
