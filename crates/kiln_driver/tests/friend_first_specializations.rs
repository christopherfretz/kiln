//! WP-5908: a specialization of a template a friend declares first has no
//! friend mark from that declaration ([class.friend], [temp.expl.spec],
//! [temp.explicit]; spec/ast.md §4.1).
//!
//! The nodes `-fdump-ast` prints for each form of specialization, against
//! clang's, with the program as text, from a precompiled header, from a
//! replayed module and from a module's declaration image; the word
//! `friend_undeclared` of an implicit one, which the order of the
//! declarations decides; and that an older module image is not used. The old
//! precompiled header is in `pch_snapshot.rs`, the old constants of a module
//! in `modules_bmi.rs`, and the access of a specialization's body in
//! `friend_first_access.rs`.

#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Output};

use How::{Image, Replay, Text};

/// How far a program goes: a module cannot export it, a module has no
/// declaration image of it for a reason that is not the mark, or it has one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum How {
    Text,
    Replay,
    Image,
}

const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

/// `@c` and `@f` are the friend declarations of a class and a function
/// template, `@C` and `@F` those and the template's definition; `S:` and `F:`
/// are the node names of a class and a function. What clang 22 and 19 print,
/// without the addresses and locations.
#[rustfmt::skip]
const FORMS: &[(&str, How, &[&str])] = &[
    (
        "@C template<> class P<void> { };",
        Image,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "@C template<> class P<void>;",
        Image,
        &["S:class P explicit_specialization"],
    ),
    (
        "@C template<> class P<void>; template<> class P<void> { };",
        Image,
        &["S:class P explicit_specialization", "S:class P definition explicit_specialization"],
    ),
    (
        "@c template<class T> class P; template<> class P<void> { }; template<class T> class P {};",
        Image,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "@C template<> class P<void> { public: int x; int g() { return x; } static int s; class I { }; enum E { e }; }; int P<void>::s = 1; inline int h(P<void> &p) { return p.g(); }",
        Text,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "@C P<int> *q; template<> class P<int> { };",
        Image,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "@C template<class T> class P<T *> { };",
        Replay,
        &[],
    ),
    (
        "@C template<class T> class P<T *>; template<class T> class P<T *> { };",
        Replay,
        &[],
    ),
    (
        "@C template<class T> class P<T *> { }; P<int *> x;",
        Replay,
        &["S:class P definition implicit_instantiation"],
    ),
    (
        "@C template<class T> class P<T *> { }; template<> class P<char *> { };",
        Replay,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "@c template<class T> class P; template<class T> class P; template<class T> class P {};",
        Image,
        &[],
    ),
    (
        "@C template class P<int>;",
        Replay,
        &["S:class P definition explicit_instantiation_definition"],
    ),
    (
        "@C extern template class P<int>;",
        Replay,
        &["S:class P definition explicit_instantiation_declaration"],
    ),
    (
        "@C extern template class P<int>; template class P<int>;",
        Replay,
        &["S:class P definition explicit_instantiation_definition", "S:class P explicit_instantiation_definition"],
    ),
    (
        "@C P<int> x;",
        Image,
        &["S:class P definition implicit_instantiation"],
    ),
    (
        "@C template<> class P<int> { }; template class P<int>;",
        Replay,
        &["S:class P definition explicit_specialization", "S:class P explicit_instantiation_definition"],
    ),
    (
        "namespace n { @C template<> class P<void> { }; }",
        Image,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "namespace n { @C } template<> class n::P<void> { };",
        Image,
        &["S:parent class P definition explicit_specialization"],
    ),
    (
        "namespace n { @C } template<> class n::P<void>;",
        Image,
        &["S:parent class P explicit_specialization"],
    ),
    (
        "namespace n { @C } template<class T> class n::P<T *> { };",
        Replay,
        &[],
    ),
    (
        "namespace n { @C } template class n::P<int>;",
        Replay,
        &["S:parent class P definition explicit_instantiation_definition"],
    ),
    (
        "namespace n { inline namespace v { @C } template<> class P<void> { }; }",
        Image,
        &["S:parent class P definition explicit_specialization"],
    ),
    (
        "@c struct B { template<class> friend class P; }; template<class T> class P {}; template<> class P<void> { };",
        Image,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "template<class X> @C template<> class P<void> { };",
        Image,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "template<class X> @c A<int> a; template<class T> class P {}; template<> class P<void> { };",
        Replay,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "struct B { template<class T> class M {}; }; struct A { template<class T> friend class B::M; }; template<> class B::M<void> { };",
        Image,
        &["S:parent class M definition explicit_specialization"],
    ),
    (
        "@c template<class T> class P { public: template<class U> class M {}; void g(); }; template<> template<> class P<void>::M<int> { }; template<> void P<int>::g() { }",
        Text,
        &["S:class P definition implicit_instantiation", "S:class P definition implicit_instantiation", "S:parent class M definition explicit_specialization"],
    ),
    (
        "@C struct B { friend class P<int>; }; template<> class P<int> { };",
        Replay,
        &["S:class P definition explicit_specialization"],
    ),
    (
        "@F template<> void f(int) {}",
        Image,
        &["F:f 'void (int)'"],
    ),
    (
        "@F template<> void f(int);",
        Image,
        &["F:f 'void (int)'"],
    ),
    (
        "@F template<> void f(int); template<> void f(int) {}",
        Replay,
        &["F:f 'void (int)'", "F:f 'void (int)'"],
    ),
    (
        "@F template<> void f<int>(int) {}",
        Image,
        &["F:f 'void (int)'"],
    ),
    (
        "@F using R = decltype(f(1)); template<> void f(int) {}",
        Image,
        &["F:referenced f 'void (int)'"],
    ),
    (
        "@f template<class U> void f(U); template<class U> void f(U) {}",
        Image,
        &[],
    ),
    (
        "@F template void f(int);",
        Replay,
        &["F:f 'void (int)'"],
    ),
    (
        "@F extern template void f(int);",
        Image,
        &[],
    ),
    (
        "@F inline void g() { f(1); }",
        Image,
        &["F:used f 'void (int)'"],
    ),
    (
        "struct A { template<class U> friend void f(U, A) {} }; inline void g() { f(1, A{}); }",
        Image,
        &["F:used friend_undeclared f 'void (int, A)' implicit-inline"],
    ),
    (
        "struct A { template<class U> friend void f(U, A) {} }; template<class U> void f(U, A); template<> void f(int, A) {}",
        Image,
        &["F:f 'void (int, A)'"],
    ),
    (
        "struct A { template<class U> friend void f(U, A) {} }; template<class U> void f(U, A); template void f(int, A);",
        Replay,
        &["F:f 'void (int, A)' implicit-inline"],
    ),
    (
        "namespace n { @F template<> void f(int) {} }",
        Image,
        &["F:f 'void (int)'"],
    ),
    (
        "namespace n { @F } template<> void n::f(int) {}",
        Image,
        &["F:parent f 'void (int)'"],
    ),
    (
        "namespace n { @F } template<> void n::f(int);",
        Image,
        &["F:parent f 'void (int)'"],
    ),
    (
        "@f template<> void f(int) {}",
        Image,
        &["F:f 'void (int)'"],
    ),
    (
        "template<class U> void f(U) {} struct A { friend void f<int>(int); }; template<> void f<int>(int) {}",
        Replay,
        &["F:f 'void (int)'", "F:f 'void (int)'"],
    ),
    (
        "@F struct B { friend void f<int>(int); }; template<> void f<int>(int) {}",
        Replay,
        &["F:f 'void (int)'", "F:f 'void (int)'"],
    ),
    (
        "struct A { friend void f(auto); }; void f(auto) {} template<> void f(int) {}",
        Image,
        &["F:f 'void (int)'"],
    ),
];

fn source(program: &str) -> String {
    let class = "struct A { template<class> friend class P; };";
    let function = "struct A { template<class U> friend void f(U); };";
    program
        .replace("@C", &format!("{class} template<class T> class P {{}};"))
        .replace("@F", &format!("{function} template<class U> void f(U) {{}}"))
        .replace("@c", class)
        .replace("@f", function)
        + "\n"
}

fn kilnpp(d: &Path, args: &[&str]) -> Output {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-w"])
        .args(args)
        .current_dir(d)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {err}");
    out
}

/// The specializations (and their redeclarations) in the dump `out`.
fn nodes(out: &Output) -> Vec<String> {
    let dump = String::from_utf8_lossy(&out.stdout);
    let shown = |l: &str| {
        let l = l.trim_start_matches(['|', '`', '-', ' ']);
        let l = l
            .strip_prefix("ClassTemplateSpecializationDecl ")
            .map(|r| format!("S:{r}"))
            .or_else(|| l.strip_prefix("FunctionDecl ").map(|r| format!("F:{r}")))?;
        // The pattern, the user `g` or `h` and the class `A<int>` are not asked for.
        let other = ["'void (U", "'void (auto", " g '", " h '", ":g '", ":h '", "struct A "];
        (!other.iter().any(|o| l.contains(o))).then_some(l)
    };
    dump.lines().filter_map(shown).collect()
}

/// The nodes for `src` as `how` says, after checking that the precompiled
/// header or the image is used.
fn nodes_by(d: &Path, src: &str, level: &str, by: &str) -> Vec<String> {
    let dump = "-fdump-ast=all-files";
    let write = |f: &str, s: &str| std::fs::write(d.join(f), s).unwrap();
    match by {
        "text" => {
            write("t.cpp", src);
            nodes(&kilnpp(d, &[level, "-fsyntax-only", dump, "t.cpp"]))
        }
        "pch" => {
            write("h.h", src);
            write("u.cpp", "int z;\n");
            kilnpp(d, &[level, "-fkiln-pch-snapshot", "-x", "c++-header", "h.h", "-o", "h.pch"]);
            let args = [level, "-v", "-include-pch", "h.pch", "-fsyntax-only", dump, "u.cpp"];
            let out = kilnpp(d, &args);
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(err.contains("matches; restoring it"), "{src}: {err}");
            nodes(&out)
        }
        _ => {
            write("m.cppm", &format!("export module m;\nexport extern \"C++\" {{\n{src}}}\n"));
            write("u.cpp", "import m;\nint z;\n");
            let make = kilnpp(
                d,
                &[level, "-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"],
            );
            let image = by == "image";
            let err = String::from_utf8_lossy(&make.stderr);
            assert!(!image || err.contains("with a declaration image of"), "{src}: {err}");
            let flag = if image { "-fkiln-bmi-image" } else { "-fno-kiln-bmi-image" };
            let args = [level, "-v", flag, "-fmodule-file=m=m.pcm", "-fsyntax-only", dump, "u.cpp"];
            let out = kilnpp(d, &args);
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                !image || err.contains("imported 'm' from its declaration image"),
                "{src}: {err}"
            );
            nodes(&out)
        }
    }
}

/// Every form, by every way a unit gets it: the node is there, and has no
/// friend word. Before WP-5908 the first declaration of an explicit
/// specialization or instantiation had no node, `f<int>` said
/// `friend_undeclared`, and a module lost its declaration image.
#[test]
fn a_specialization_has_no_friend_mark_from_its_template() {
    let d = scratch::scratch("friend_first_specializations");
    for &(program, how, want) in FORMS {
        let src = source(program);
        for level in LEVELS {
            let ways: &[&str] = match how {
                Text => &["text", "pch"],
                Replay => &["text", "pch", "replay"],
                Image => &["text", "pch", "replay", "image"],
            };
            for by in ways {
                assert_eq!(nodes_by(&d, &src, level, by), want, "{level} {by}: {src}");
            }
        }
    }
}

/// clang decides `friend_undeclared` when it makes the implicit
/// specialization: no declaration of the template but friends' came before.
/// clang 19 also prints it when the friend is the definition, wherever the
/// other declarations are. An image has the specialization's record after the
/// declaration that follows the use, and carries the answer.
#[test]
fn an_implicit_specialization_is_a_friend_only_if_its_template_is_so_far() {
    let friend = "template<class U> friend void f(U, A)";
    let (decl, body) = ("template<class U> void f(U, A);", "template<class U> void f(U, A) {}");
    let g = "inline void g() { f(1, A{}); }";
    let class = |rest: &str| format!("struct A {{ {friend}{rest} }};");
    let (only, defined) = (class(";"), class(" {}"));
    let second = format!("struct C {{ {friend}; }};");
    let forward = format!("struct A; {decl}");
    let d = scratch::scratch("friend_first_implicit");
    // The program, and whether levels 22 and 19 say `friend_undeclared`.
    for (parts, marked) in [
        (vec![&*only, g], [true, true]),
        (vec![&*defined, g], [true, true]),
        (vec![&*only, decl, g], [false, false]),
        (vec![&*only, body, g], [false, false]),
        (vec![&*only, g, decl], [true, true]),
        (vec![&*only, g, body], [true, true]),
        (vec![&*defined, decl, g], [false, true]),
        (vec![&*only, body, &*second, g], [false, false]),
        (vec![&*forward, &*only, g], [false, false]),
        (vec![&*forward, &*only, body, g], [false, false]),
        (vec![&*forward, &*defined, g], [false, true]),
    ] {
        let src = parts.join("\n") + "\n";
        for (level, marked) in LEVELS.into_iter().zip(marked) {
            for by in ["text", "pch", "replay", "image"] {
                let got = nodes_by(&d, &src, level, by);
                assert_eq!(got.len(), 1, "{level} {by}: {src}{got:?}");
                assert_eq!(got[0].contains("friend_undeclared"), marked, "{level} {by}: {src}");
            }
        }
    }
}

/// An explicit instantiation of a specialization made while only friends
/// declared its template: clang keeps `friend_undeclared` on the node, kiln
/// does not (spec/ast-dump.md §5), as the instantiation is no friend.
#[test]
fn an_explicit_instantiation_is_no_friend() {
    let d = scratch::scratch("friend_first_explicit_inst");
    let friend = "struct A { template<class U> friend void f(U, A) {} };\n";
    let decl = "template<class U> void f(U, A);\n";
    let used = "inline void g() { f(1, A{}); }\n";
    let inst = "template void f(int, A);\n";
    for level in LEVELS {
        for src in [[friend, decl, inst].concat(), [friend, used, decl, inst].concat()] {
            let got = nodes_by(&d, &src, level, "text");
            assert_eq!(got.len(), 1, "{level}: {src}{got:?}");
            assert!(!got[0].contains("friend"), "{level}: {src}{got:?}");
        }
    }
}

/// An image of an earlier kiln has no mark of its own for an implicit
/// specialization: the module's text is replayed instead.
#[test]
fn an_older_image_is_replayed() {
    use kiln_pp::bmi;
    let d = scratch::scratch("friend_first_old_image");
    let src = source("@F inline void g() { f(1); } template<> void f(long) {}");
    let want = nodes_by(&d, &src, LEVELS[0], "image");
    assert_eq!(want.len(), 2, "{want:?}");
    let mut c = bmi::read(&std::fs::read(d.join("m.pcm")).unwrap()).unwrap();
    for older in [225u32, 312] {
        let image = c.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        image.bytes[..4].copy_from_slice(&older.to_le_bytes());
        std::fs::write(d.join("old.pcm"), bmi::write(&c)).unwrap();
        let args = ["-v", "-fkiln-bmi-image", "-fmodule-file=m=old.pcm", "-fsyntax-only"];
        let out = kilnpp(&d, &[&args[..], &["-fdump-ast=all-files", "u.cpp"]].concat());
        let err = String::from_utf8_lossy(&out.stderr);
        let why = format!("replayed 'm': its declaration image version is {older}, expected ");
        assert!(err.contains(&why), "{err}");
        assert_eq!(nodes(&out), want, "{older}");
    }
}
