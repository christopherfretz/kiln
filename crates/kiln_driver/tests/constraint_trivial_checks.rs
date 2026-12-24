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
        // A module with a reflection value has no image and is replayed.
        let image = kind == "-fkiln-bmi-image" && !made.concat().contains("= ^^");
        assert_eq!(notes.contains("with a declaration image"), image, "{notes}");
        let note = if image { "imported 'm' from its declaration image" } else { "" };
        found.push((kind, keys(dir, level, &[kind, "-fmodule-file=m=m.pcm"], note)));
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

/// An image from the version before the list is refused: the module is
/// replayed, and its checks are made again. (The PCH: `section_header` in
/// `pch_snapshot.rs`.)
#[test]
fn an_image_without_the_list_is_replayed() {
    use kiln_pp::bmi;
    const BEFORE: u32 = 225;
    let dir = scratch("constraint-trivial-checks-version");
    let (_, inside, late) = LATE[0];
    let made = format!("struct P {{ int i; {inside} }};\n{ASKED}{}", first("x"));
    carried(&dir, "22", [&made, "", ""], &format!("{late}{}", first("y")));
    let version = kiln_sema::MODULE_IMAGE_VERSION;
    let mut file = bmi::read_file(&dir.join("m.pcm")).unwrap();
    let image = file.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
    assert!(version > BEFORE && image.bytes[..4] == version.to_le_bytes());
    image.bytes[..4].copy_from_slice(&BEFORE.to_le_bytes());
    std::fs::write(dir.join("older.pcm"), bmi::write(&file)).unwrap();
    let note =
        format!("replayed 'm': its declaration image version is {BEFORE}, expected {version}");
    let args = ["-fkiln-bmi-image", "-fmodule-file=m=older.pcm"];
    assert_eq!(keys(&dir, "22", &args, &note), CERTIFIED);
}
