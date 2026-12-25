//! The satisfaction keys of functions whose constraints are not written on
//! them as such (WP-6249, spec/ast.md §18.14.11): an abbreviated member, a
//! deduction guide made from a constrained constructor, and the `==` that a
//! constrained defaulted `<=>` declares.
//!
//! Each has a pair of programs in which moving a class to another namespace
//! changes the answer of the constraint. Such a key is no certificate unless
//! its rows show the change.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("kiln-shared-clauses-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

const ORDERING: &str = "namespace std { struct strong_ordering { int v; \
     static const strong_ordering less, equal, equivalent, greater; \
     friend constexpr bool operator==(strong_ordering a, int) { return a.v == 0; } }; \
     inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0}, \
     strong_ordering::equivalent{0}, strong_ordering::greater{1}; }\n";
const DUMP: [&str; 2] = ["-fsyntax-only", "-fkiln-dump-written-refs"];

/// The sorted lines of kiln's dump for `args` about the satisfaction keys
/// that begin with `of`, with `acme::S` written as `legacy::S`.
fn key_lines(dir: &Path, level: &str, of: &str, args: &[&[&str]]) -> Vec<String> {
    lines_and_messages(dir, level, of, args).0
}

/// [`key_lines`], and kiln's messages.
fn lines_and_messages(
    dir: &Path,
    level: &str,
    of: &str,
    args: &[&[&str]],
) -> (Vec<String>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .current_dir(dir)
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-std=c++20", "-w"])
        .args(["-fkiln-written-ref-keys", &format!("-fclang-compat={level}")])
        .args(args.concat())
        .output()
        .unwrap();
    let messages = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{messages}");
    // A mark of the unit itself, which is not carried (§18.14.14).
    let mut lines: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .replace("acme::S", "legacy::S")
        .lines()
        .filter(|l| l.starts_with(&format!("keys  key=sat:{of}")))
        .filter(|l| !l.contains(" discarded-only="))
        .map(str::to_owned)
        .collect();
    lines.sort();
    (lines, messages)
}

/// A class about which every check is accounted for, and one that has a
/// function of its own: a check that reads it counts one miss (WP-5685).
const CLOSED: &str = "struct S { using n = int; };";
const OPEN: &str =
    "struct S { using n = int; std::strong_ordering operator<=>(const S &) const = default; };";

/// The lines for `text` with class `s` in `legacy`, and with it in `acme`.
fn before_and_after(tag: &str, s: &str, text: &str, level: &str, of: &str) -> [Vec<String>; 2] {
    let dir = scratch(&format!("{tag}-{level}"));
    ["legacy", "acme"].map(|ns| {
        let text = format!(
            "{ORDERING}namespace acme {{ template <class T> int hit(T); }}\n\
             namespace {ns} {{ {s} }}\nnamespace here = {ns};\n{text}\n"
        );
        fs::write(dir.join("t.cpp"), text).unwrap();
        key_lines(&dir, level, of, &[&DUMP, &["t.cpp"]])
    })
}

fn summary(lines: &[String]) -> &str {
    let mut of = lines.iter().filter(|l| l.contains(" rows="));
    let line = of.next().unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(of.next().is_none(), "{lines:#?}");
    line.split_once(" rows=").unwrap().1
}

const EQUALITY: &str = "template <class T> struct W { int t; std::strong_ordering \
     operator<=>(const W &) const requires(sizeof(typename T::n) > 0) = default; };\n\
     bool f(W<here::S> a) { return a == a; }";
const EQUALITY_TWIN: &str = "template <class T> struct W { int t; std::strong_ordering \
     operator<=>(const W &) const requires(!requires(T t) { hit(t); }) = default; };\n\
     template <class T> constexpr int pick() \
     { if constexpr (requires(W<T> w) { w == w; }) return 7; else return 50; }\n";

/// The key of an abbreviated member counts one miss (WP-5645), and so does
/// that of a guide (WP-5685): neither is a certificate, whatever the
/// constraint is.
#[test]
fn a_member_and_a_guide_are_no_certificates() {
    let programs = [
        (
            "member",
            "A::put@",
            "struct A { int put(auto t) requires(sizeof(t) > 0) { return 7; } };\n\
             int x = A{}.put(here::S{});",
        ),
        (
            "member_twin",
            "A::put@",
            "struct A { int put(auto t) requires(!requires { hit(t); }) { return 7; } \
             int put(...) { return 50; } };\nint x = A{}.put(here::S{});",
        ),
        (
            "guide",
            "<deduction guide for tup>@",
            "template <class E> struct tup { tup(E) requires(sizeof(E) > 0) {} };\n\
             tup t{here::S{}};",
        ),
        (
            "guide_twin",
            "<deduction guide for tup>@",
            "template <class X> struct tup { template <class E> tup(X, E) \
             requires(!requires(E e) { hit(e); }) {} tup(...) {} static constexpr int n = 7; };\n\
             template <> struct tup<void> { tup(...) {} static constexpr int n = 50; };\n\
             tup(...) -> tup<void>;\nint x = decltype(tup(1, here::S{}))::n;",
        ),
    ];
    for (tag, of, text) in programs {
        for level in ["19", "22"] {
            for lines in before_and_after(tag, OPEN, text, level, of) {
                let line = summary(&lines);
                assert!(line.contains(" unaccounted=1 "), "{tag}, level {level}: {line}");
                assert!(line.ends_with(" cert=0"), "{tag}, level {level}: {line}");
            }
        }
    }
}

/// The `==` that a constrained defaulted `<=>` declares has the account of
/// that function's clause, a member's and a friend's. It counts what the key
/// of the `<=>` counts: nothing for a closed class, one miss for the other.
#[test]
fn the_implicit_equality_has_the_account_of_the_clause() {
    let friend = |s: &str| {
        s.replace("std::strong_ordering operator", "friend std::strong_ordering operator")
            .replace("(const W &) const", "(const W &, const W &)")
    };
    let twin = format!("{EQUALITY_TWIN}int x = pick<here::S>();");
    for level in ["19", "22"] {
        for (tag, text, of) in [
            ("equality", EQUALITY.to_owned(), "W<legacy::S>::operator==@"),
            ("equality_friend", friend(EQUALITY), "W<legacy::S>::operator==("),
        ] {
            for (class, account) in [(CLOSED, "0 cert=1"), (OPEN, "1 cert=0")] {
                let expected = format!("1 unaccounted={account}");
                for lines in before_and_after(tag, class, &text, level, of) {
                    assert_eq!(summary(&lines), expected, "{tag}, level {level}");
                }
                let spaceship = text.replace("return a == a", "return a <=> a == 0");
                let of = of.replace("==", "<=>");
                for lines in before_and_after(tag, class, &spaceship, level, &of) {
                    assert_eq!(summary(&lines), expected, "{tag}, the `<=>`, level {level}");
                }
            }
        }
        for (tag, text, of) in [
            ("equality_twin", twin.clone(), "W<legacy::S>::operator==@"),
            ("equality_twin_friend", friend(&twin), "operator==@"),
        ] {
            for (class, n, cert) in [(CLOSED, 0, 1), (OPEN, 1, 0)] {
                let [before, after] = before_and_after(tag, class, &text, level, of);
                let expected = format!("1 unaccounted={n} cert={cert}");
                assert_eq!(summary(&before), expected, "{tag}, level {level}");
                let expected = format!("1 unaccounted={n} unsatisfied cert={cert}");
                assert_eq!(summary(&after), expected, "{tag}: {level}");
                assert!(after.iter().any(|l| l.contains("-> acme::hit")), "{tag}: {after:#?}");
            }
        }
    }
}

/// The account of the `==` in a precompiled header and a module file is the
/// one of the text. A module in which a defaulted `<=>` declared an `==` has
/// no image, so its reader has the lines from the replayed module. When such
/// a module gets an image, this test fails and has to compare its lines.
#[test]
fn the_account_of_the_implicit_equality_is_carried() {
    let header = format!(
        "{ORDERING}namespace acme {{ template <class T> int hit(T); struct B {{}}; }}\n\
         {EQUALITY_TWIN}\ninline int own() {{ return pick<acme::B>(); }}\n"
    );
    let unit = "namespace legacy { struct S {}; }\n\
                int x = pick<legacy::S>() + pick<acme::B>();\n";
    for level in ["19", "22"] {
        let dir = scratch(&format!("carried-{level}"));
        let file = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
        let kiln = |args: &[&[&str]]| key_lines(&dir, level, "W<", args);
        let two = |lines: &[String]| {
            let n = lines.iter().filter(|l| l.contains(" unaccounted=0 ")).count();
            assert_eq!(n, 2, "{lines:#?}");
        };
        file("h.h", &header);
        file("u.cpp", unit);
        let included = kiln(&[&DUMP, &["-include", "h.h", "u.cpp"]]);
        two(&included);
        let _ = kiln(&[&["-x", "c++-header", "h.h", "-o", "h.pch"]]);
        let carried = kiln(&[&DUMP, &["-include-pch", "h.pch", "u.cpp"]]);
        assert_eq!(included, carried, "precompiled header, level {level}");

        file("m.cppm", &format!("\n\n{header}"));
        file("t.cpp", &format!("#include \"m.cppm\"\n{unit}"));
        let included = kiln(&[&DUMP, &["t.cpp"]]);
        two(&included);
        file("m.cppm", &format!("export module m;\nexport {{\n{header}}}\n"));
        file("t.cpp", &format!("import m;\n{unit}"));
        let refused =
            "no declaration image: a defaulted three-way comparison that declared an equality";
        for (image, said) in [("-fno-kiln-bmi-image", ""), ("-fkiln-bmi-image", refused)] {
            let module = ["-v", image, "--precompile", "m.cppm", "-o", "m.pcm"];
            let (_, messages) = lines_and_messages(&dir, level, "W<", &[&module]);
            assert!(messages.contains(said), "{messages}");
            let carried = kiln(&[&DUMP, &[image, "-fmodule-file=m=m.pcm", "t.cpp"]]);
            assert_eq!(included, carried, "module, {image}, level {level}");
        }
    }
}
