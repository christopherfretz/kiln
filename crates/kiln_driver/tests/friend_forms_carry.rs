//! A friend's written form (spec/ast.md §23, WP-3164) through
//! `kiln++`: `-fkiln-dump-friend-forms` prints the rows; a PCH snapshot
//! carries them in declaration order ([cpp.include]: a precompiled
//! prefix must not change them), and a friend imported from a module's
//! declaration image ([module.import]) answers `NotCarried`.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

use kiln_ast::decl::{DeclKind, FriendKind, FriendTarget};
use kiln_ast::dump::AstNames;
use kiln_ast::friend_form::{
    FriendBindingRule, FriendDeclSpecBits, FriendFormAnswer, FriendFormKind,
};
use kiln_ast::types::{PrintOptions, TypeNames};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// Runs `kiln++ args` in `dir`: (exit code, stdout, stderr).
fn kiln(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
}

/// Friends of every kind with a row, in a header.
const HEADER: &str = "#pragma once\n\
template <int N> struct Bq { void g(); struct Y {}; template <int M> void t(); };\n\
int f(...);\n\
template <int U> void h();\n\
template <class T> struct Z { Z(); };\n\
namespace N { void k(); }\n\
template <class T> struct S {\n\
  friend void Bq<sizeof(sizeof(f(T())))>::g();\n\
  friend void h<sizeof(sizeof(f(T())))>();\n\
  friend void Bq<8>::t<sizeof(sizeof(f(T())))>();\n\
  friend void Bq<sizeof(T)>::g();\n\
  friend Z<T>::Z();\n\
};\n\
struct Q { friend void ::N::k(); };\n";

const MAIN: &str = "struct R { friend void N::k(); };\nS<int> s;\n";

const DEFERRED_BINDING_PATTERNS: &str =
    include_str!("../../../tests/conformance/temp.friend/deferred-binding-patterns.cpp");
const INSTANTIATE_BINDINGS: &str = "template struct sample::Entry<int>;\n\
    template struct sample::Pool<int>;\n";

fn assert_deferred_binding_dump(dump: &str) {
    assert_eq!(
        dump.matches("bound=none status=deferred-to-instantiation introduces=false").count(),
        4,
        "{dump}"
    );
    assert_eq!(
        dump.matches("FriendBinding Ordinary bound=none introduces=false").count(),
        1,
        "{dump}"
    );
    for name in ["Entry@", "EntryScope@", "PoolItem@", "use_entry@", "check_entry@"] {
        assert!(dump.contains(&format!("bound=sample::{name}")), "missing {name}:\n{dump}");
    }
}

#[test]
fn deferred_friend_bindings_survive_snapshot_restore() {
    let dir = scratch("deferred-binding-pch");
    std::fs::write(dir.join("p.h"), DEFERRED_BINDING_PATTERNS).unwrap();
    std::fs::write(dir.join("use.cpp"), INSTANTIATE_BINDINGS).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let dump = ["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-friend-bindings"];
        let (code, direct, err) =
            kiln(&dir, &[&dump[..], &["-include", "p.h", "use.cpp"]].concat());
        assert_eq!(code, 0, "{err}");
        assert_deferred_binding_dump(&direct);
        let (code, _, err) =
            kiln(&dir, &["-std=c++20", compat, "-x", "c++-header", "p.h", "-o", "p.pch"]);
        assert_eq!(code, 0, "{err}");
        let (code, restored, err) =
            kiln(&dir, &[&dump[..], &["-include-pch", "p.pch", "use.cpp"]].concat());
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("snapshot-timing: restore"), "{err}");
        assert_eq!(restored, direct);
    }
}

#[test]
fn deferred_friend_bindings_survive_module_image() {
    let dir = scratch("deferred-binding-image");
    let unit = format!("export module deferred;\nexport {{\n{DEFERRED_BINDING_PATTERNS}\n}}\n");
    std::fs::write(dir.join("deferred.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("import deferred;\n{INSTANTIATE_BINDINGS}"))
        .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let common = ["-std=c++20", compat, "-v", "-fkiln-bmi-image"];
        let (code, _, err) = kiln(
            &dir,
            &[&common[..], &["--precompile", "deferred.cppm", "-o", "deferred.pcm"]].concat(),
        );
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("with a declaration image of "), "{err}");
        let (code, dump, err) = kiln(
            &dir,
            &[
                &common[..],
                &[
                    "-fsyntax-only",
                    "-fkiln-dump-friend-bindings",
                    "-fmodule-file=deferred=deferred.pcm",
                    "use.cpp",
                ],
            ]
            .concat(),
        );
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("imported 'deferred' from its declaration image"), "{err}");
        assert_deferred_binding_dump(&dump);
    }
}

/// The dump flag's golden, and the same rows (positions in the header)
/// whether the header is included or restored from its snapshot.
#[test]
fn rows_survive_a_snapshot_in_order() {
    let dir = scratch("pch");
    std::fs::write(dir.join("p.h"), HEADER).unwrap();
    std::fs::write(dir.join("m.cpp"), MAIN).unwrap();
    let dump = ["-std=c++26", "-fsyntax-only", "-fkiln-dump-friend-forms"];
    let (code, direct, err) = kiln(&dir, &[&dump[..], &["-include", "p.h", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    let want = "p.h:8:41 FriendForm function qualifier 'Bq<sizeof (sizeof (f(T())))>::' name 'g'@p.h:8:41\n\
                p.h:9:13 FriendForm specialization name 'h'@p.h:9:13 args <sizeof (sizeof (f(T())))> entity h@p.h:4:23 found [h@p.h:4:23]\n\
                p.h:10:20 FriendForm specialization qualifier 'Bq<8>::' name 't'@p.h:10:20 args <sizeof (sizeof (f(T())))> entity Bq<8>::t@p.h:2:75 found [Bq<8>::t@p.h:2:75]\n\
                p.h:11:28 FriendForm function qualifier 'Bq<sizeof(T)>::' name 'g'@p.h:11:28 entity Bq::g@p.h:2:35 found [Bq::g@p.h:2:35] dependent found-complete\n\
                p.h:12:14 FriendForm constructor qualifier 'Z<T>::' name 'Z<T>'@p.h:12:14 entity Z::Z<T>@p.h:5:31 dependent\n\
                p.h:14:29 FriendForm function qualifier '::N::' name 'k'@p.h:14:29 global\n\
                1:27 FriendForm function qualifier 'N::' name 'k'@1:27\n";
    assert_eq!(direct, want);

    let (code, _, err) = kiln(&dir, &["-std=c++26", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, restored, err) =
        kiln(&dir, &[&dump[..], &["-include-pch", "p.pch", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "the snapshot was not restored:\n{err}");
    assert_eq!(restored, direct);
}

#[test]
fn dependent_function_friend_lookup_set_survives_pch_snapshot() {
    let dir = scratch("dependent-friend-found-pch");
    let header = "namespace N { int h(long); int h(double); }
template<class T> struct S { friend int N::h(T); };
template<class T> struct Unknown { friend void T::u(); };
template<class T> struct New { friend void introduced(T); };
";
    std::fs::write(dir.join("p.h"), header).unwrap();
    std::fs::write(dir.join("m.cpp"), "template struct S<long>;\n").unwrap();
    let dump = ["-std=c++26", "-fsyntax-only", "-fkiln-dump-friend-forms"];
    let (code, direct, err) = kiln(&dir, &[&dump[..], &["-include", "p.h", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(
        direct.contains("found [N::h@p.h:1:19, N::h@p.h:1:32] dependent found-complete"),
        "{direct}"
    );
    assert!(
        direct.lines().any(|line| line.contains("name 'u'") && line.ends_with(" dependent")),
        "{direct}"
    );
    assert!(
        direct.lines().any(|line| line.contains("name 'introduced'")
            && line.ends_with(" dependent found-complete")
            && !line.contains("found [")),
        "{direct}"
    );
    let (code, _, err) = kiln(&dir, &["-std=c++26", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, restored, err) =
        kiln(&dir, &[&dump[..], &["-include-pch", "p.pch", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "{err}");
    assert_eq!(restored, direct);
}

#[test]
fn dependent_function_friend_lookup_set_survives_module_import() {
    let dir = scratch("dependent-friend-found-image");
    std::fs::write(dir.join("use.cpp"), "import friend_found;\nN::S<long> s;\n").unwrap();
    for (qualifier, image) in [("", true), ("N::", false)] {
        let unit = format!(
            "export module friend_found;
export namespace N {{
  int h(long);
  int h(double);
  template<class U> int g(U, long);
  template<class U> int g(U, double);
  template<class T> struct S {{
    friend int {qualifier}h(T);
    template<class U> friend int {qualifier}g(U, T);
    friend int hidden(T);
  }};
}}
"
        );
        std::fs::write(dir.join("friend_found.cppm"), unit).unwrap();
        let (code, _, err) = kiln(
            &dir,
            &[
                "-v",
                "-std=c++26",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "friend_found.cppm",
                "-o",
                "friend_found.pcm",
            ],
        );
        assert_eq!(code, 0, "{err}");
        assert_eq!(err.contains("with a declaration image of "), image, "{err}");
        let (code, dump, err) = kiln(
            &dir,
            &[
                "-v",
                "-std=c++26",
                "-fsyntax-only",
                "-fkiln-bmi-image",
                "-fkiln-dump-friend-forms",
                "-fmodule-file=friend_found=friend_found.pcm",
                "use.cpp",
            ],
        );
        assert_eq!(code, 0, "{err}");
        assert_eq!(
            err.contains("imported 'friend_found' from its declaration image"),
            image,
            "{err}"
        );
        assert!(
            dump.contains(
                "found [N::h@friend_found.cppm:3:7, N::h@friend_found.cppm:4:7] dependent found-complete"
            ),
            "{dump}"
        );
        assert!(
            dump.lines().any(|row| row.contains("name 'hidden'")
                && row.ends_with(" dependent found-complete")
                && !row.contains("found [")),
            "{dump}"
        );
        assert!(
            dump.contains(
                "found [N::g@friend_found.cppm:5:25, N::g@friend_found.cppm:6:25] dependent found-complete"
            ),
            "{dump}"
        );
    }
}

#[test]
fn dependent_friend_lookup_outside_image_keeps_declaration_image() {
    let dir = scratch("dependent-friend-external-lookup");
    std::fs::write(dir.join("use.cpp"), "import c3;\nN::B<long> b;\n").unwrap();
    for (portable, found_in_image) in [("", None), ("  void f(double);\n", Some(5))] {
        let source = format!(
            "export module c3;
export namespace N {{
  template<class T> struct A {{ friend void f(T) {{}} }};
  inline A<int> a;
{portable}  template<class T> struct B {{ friend void f(T); }};
}}
"
        );
        std::fs::write(dir.join("c3.cppm"), source).unwrap();

        let (code, direct, err) = kiln(
            &dir,
            &[
                "-std=c++26",
                "-fsyntax-only",
                "-fkiln-dump-friend-forms",
                "-x",
                "c++-module",
                "c3.cppm",
            ],
        );
        assert_eq!(code, 0, "{err}");
        let pattern = direct.lines().last().unwrap();
        assert!(
            pattern.contains("found [N::f@3:") && pattern.ends_with("dependent found-complete"),
            "{direct}"
        );

        let (code, _, err) = kiln(
            &dir,
            &[
                "-v",
                "-std=c++26",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "c3.cppm",
                "-o",
                "c3.pcm",
            ],
        );
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("with a declaration image of "), "{err}");

        let (code, dump, err) = kiln(
            &dir,
            &[
                "-v",
                "-std=c++26",
                "-fsyntax-only",
                "-fkiln-bmi-image",
                "-fkiln-dump-friend-forms",
                "-fmodule-file=c3=c3.pcm",
                "use.cpp",
            ],
        );
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("imported 'c3' from its declaration image"), "{err}");
        let pattern = dump.lines().last().unwrap();
        assert!(pattern.ends_with(" dependent"), "{dump}");
        if let Some(line) = found_in_image {
            assert!(pattern.contains(&format!("found [N::f@c3.cppm:{line}:8]")), "{dump}");
        } else {
            assert!(!pattern.contains("found ["), "{dump}");
        }
    }
}

/// A unit's friends imported from its declaration image have no row the
/// image carries: `NotCarried`, not `None` (§23.4, §23.5).
#[test]
fn image_friends_are_not_carried() {
    let dir = scratch("image");
    let unit = "export module fm;\n\
                export struct A { friend void f(A); friend class B; int x; };\n\
                export void f(A);\n\
                export namespace Clients { namespace N { template<class T> struct Peer; }\n\
                using N::Peer; struct C { template<class T> friend struct Peer; }; }\n";
    std::fs::write(dir.join("fm.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), "import fm;\nA a; Clients::C c;\n").unwrap();
    let pcm = dir.join("fm.pcm");
    let pcm = pcm.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-v",
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "fm.cppm",
            "-o",
            pcm,
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "{err}");
    let file = format!("-fmodule-file=fm={pcm}");
    let (code, _, err) =
        kiln(&dir, &["-v", "-std=c++26", "-fsyntax-only", "-fkiln-bmi-image", &file, "use.cpp"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("imported 'fm' from its declaration image"), "{err}");
    let user = dir.join("use.cpp");
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++26",
        "-fkiln-bmi-image",
        &format!("-fmodule-file=fm={pcm}"),
        user.to_str().unwrap(),
    ]
    .iter()
    .map(|&s| s.to_owned())
    .collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let friends: Vec<_> =
            ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend).collect();
        assert_eq!(friends.len(), 3);
        for &d in &friends[..2] {
            let b = ast.friend_binding(d);
            assert_eq!(b.rule, FriendBindingRule::InnermostNamespace);
            assert!(b.introduces);
            let target = b.bound.expect("image-carried friend binding");
            assert_eq!(target, ast.first(target));
            let expected = match ast.decls.friend_target(d) {
                FriendTarget::Decl(f) => f,
                FriendTarget::Type { owned_tag, .. } => owned_tag.unwrap(),
            };
            assert_eq!(target, ast.first(expected));
        }
        let b = ast.friend_binding(friends[2]);
        assert_eq!(b.rule, FriendBindingRule::InnermostNamespace);
        assert!(!b.introduces);
        let via = b.via.expect("image-carried using-declaration");
        assert_eq!(ast.decls.get(via).kind(), DeclKind::Using);
        let mut bound = String::new();
        AstNames::new(ast).write_decl_name(b.bound.unwrap(), true, &mut bound);
        assert_eq!(bound, "Clients::N::Peer");
        friends.iter().all(|&d| matches!(ast.friend_form(d), FriendFormAnswer::NotCarried))
    })
    .unwrap();
    assert_eq!((r.value, r.errors), (Some(true), 0), "{:?}", r.first_error);
}

#[test]
fn friend_binding_dump_survives_a_snapshot() {
    let dir = scratch("binding-pch");
    let header = "namespace N { struct Known; template<class X> void pick(X);\n\
        inline namespace I { void visit(int); template<class X> struct Visible; }\n\
        namespace Sub { template<class X> struct Peer; } using Sub::Peer;\n\
        struct Holder { friend Known; friend struct Hidden; friend void f(Holder);\n\
                        friend void pick<>(Holder); friend void N::visit(int);\n\
                        template<class X> friend struct Visible; template<class X> friend struct Peer; }; }\n\
        template<class X> struct Dep { friend X; };\n\
        namespace Left { template<class X> void pick(X); }\n\
        namespace Right { template<class X> void pick(X*); }\n\
        namespace Client { using Left::pick; using Right::pick;\n\
        template<class X> struct Mix { friend void pick<>(X*); }; }\n";
    std::fs::write(dir.join("p.h"), header).unwrap();
    std::fs::write(
        dir.join("m.cpp"),
        "template struct Dep<N::Known>;\n\
                                    template struct Client::Mix<int>;\n",
    )
    .unwrap();
    let dump = ["-std=c++26", "-fsyntax-only", "-fkiln-dump-friend-bindings"];
    let (code, direct, err) = kiln(&dir, &[&dump[..], &["-include", "p.h", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(direct.contains("FriendBinding Ordinary bound=N::Known@"), "{direct}");
    assert!(direct.contains("FriendBinding InnermostNamespace bound=N::Hidden@"), "{direct}");
    assert!(direct.contains("FriendBinding Ordinary bound=N::pick<"), "{direct}");
    assert!(direct.contains("template=N::pick@"), "{direct}");
    assert_eq!(direct.matches("introduces=true").count(), 2, "{direct}");
    assert!(direct.contains("FriendBinding Qualified bound=N::I::visit@"), "{direct}");
    assert!(
        direct.contains("FriendBinding InnermostNamespaceSubtree bound=N::I::Visible@"),
        "{direct}"
    );
    let peer = direct.lines().find(|l| l.contains("bound=N::Sub::Peer@")).unwrap_or("");
    assert!(
        peer.contains("FriendBinding InnermostNamespace bound=") && peer.contains("via=N::Peer@"),
        "{direct}"
    );
    let overload = direct.lines().find(|l| l.contains("bound=Right::pick<int>@")).unwrap_or("");
    assert!(
        overload.contains("template=Right::pick@") && overload.contains("via=Client::pick@"),
        "{direct}"
    );
    assert_eq!(direct.lines().count(), 11, "{direct}");
    let (code, _, err) = kiln(&dir, &["-std=c++26", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, restored, err) =
        kiln(&dir, &[&dump[..], &["-include-pch", "p.pch", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "{err}");
    assert_eq!(restored, direct);
}

/// §23.2 / §23.5 (WP-3732): friend decl-specifiers and their token locations
/// survive a PCH snapshot in declaration order.
#[test]
fn specifier_rows_survive_a_snapshot() {
    let dir = scratch("spec-pch");
    let hdr = "#pragma once\n\
               template <class T> struct A { struct X { constexpr X(int); }; };\n\
               struct M { constexpr inline int m(); };\n\
               template <class T> struct S {\n\
                 friend constexpr A<T>::X::X(int);\n\
                 friend consteval int f();\n\
                 friend constexpr inline int M::m();\n\
               };\n";
    let main = "S<int> s;\n";
    std::fs::write(dir.join("p.h"), hdr).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();
    let dump = ["-std=c++26", "-fsyntax-only", "-fkiln-dump-friend-forms"];
    let (code, direct, err) = kiln(&dir, &[&dump[..], &["-include", "p.h", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(direct.contains("FriendForm constructor constexpr@p.h:5:8 "), "{direct}");
    assert!(direct.contains("FriendForm function consteval@p.h:6:8 "), "{direct}");
    assert!(direct.contains("FriendForm function constexpr@p.h:7:8 inline@p.h:7:18 "), "{direct}");

    let (code, _, err) = kiln(&dir, &["-std=c++26", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, restored, err) =
        kiln(&dir, &[&dump[..], &["-include-pch", "p.pch", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "the snapshot was not restored:\n{err}");
    assert_eq!(restored, direct);
}

/// [dcl.constexpr]/1 (WP-5928): a friend that names a function template
/// specialization changes nothing of the specialization's `constexpr` or
/// `consteval`, also when the template comes from a module's declaration
/// image and the friend is written by the importer.
#[test]
fn friend_specialization_keeps_an_image_templates_constexpr() {
    let dir = scratch("friend-spec-image");
    let unit = "export module fs;\n\
                export template <class T> constexpr T f(T x) { return x; }\n\
                export template <class T> consteval T now(T x) { return x; }\n\
                export template <class T> T plain(T x) { return x; }\n";
    std::fs::write(dir.join("fs.cppm"), unit).unwrap();
    let friends = "import fs;\n\
                   template <class T> struct A {\n\
                     friend T f<T>(T);\n\
                     friend T now<T>(T);\n\
                     friend constexpr T plain<T>(T);\n\
                   };\n\
                   template struct A<int>;\n\
                   struct B { friend long f<long>(long); friend long now<long>(long); };\n";
    let valid = "static_assert(f(5) == 5 && now(5) == 5 && f(5L) == 5 && now(5L) == 5);\n\
                 int arr[f(3)];\n\
                 int run(int x) { return plain(x) + f(x); }\n";
    std::fs::write(dir.join("use.cpp"), format!("{friends}{valid}")).unwrap();
    let invalid = "static_assert(plain(5) == 5);\nint (*p)(int) = &now<int>;\n";
    std::fs::write(dir.join("bad.cpp"), format!("{friends}{invalid}")).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let common = ["-std=c++20", compat, "-v", "-fkiln-bmi-image"];
        let (code, _, err) =
            kiln(&dir, &[&common[..], &["--precompile", "fs.cppm", "-o", "fs.pcm"]].concat());
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("with a declaration image of "), "{err}");
        let import = |file: &str| {
            let (code, _, err) = kiln(
                &dir,
                &[&common[..], &["-fsyntax-only", "-fmodule-file=fs=fs.pcm", file]].concat(),
            );
            assert!(err.contains("imported 'fs' from its declaration image"), "{err}");
            (code, err)
        };
        let (code, err) = import("use.cpp");
        assert_eq!(code, 0, "{err}");
        let (code, err) = import("bad.cpp");
        assert_eq!(code, 1, "{err}");
        assert_eq!(err.matches(" error: ").count(), 2, "{err}");
        assert!(err.contains("non-constexpr function 'plain<int>' cannot be used"), "{err}");
        assert!(err.contains("cannot take address of consteval function 'now<int>'"), "{err}");
    }
}

/// §23.2 / §23.5 (WP-3732): unqualified friend decl-specifiers and their token
/// locations survive a module declaration image round-trip.
#[test]
fn specifier_rows_survive_module_image() {
    let dir = scratch("spec-image");
    let unit = "export module fms;\n\
                export struct A {\n\
                  friend constexpr int f(A);\n\
                  friend constexpr inline int g(A);\n\
                  friend consteval int h(A);\n\
                };\n\
                export constexpr int f(A) { return 1; }\n\
                export constexpr inline int g(A) { return 2; }\n\
                export consteval int h(A) { return 3; }\n";
    std::fs::write(dir.join("fms.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), "import fms;\nA a;\n").unwrap();
    let pcm = dir.join("fms.pcm");
    let pcm = pcm.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-v",
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "fms.cppm",
            "-o",
            pcm,
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "{err}");
    let file = format!("-fmodule-file=fms={pcm}");
    let (code, _, err) =
        kiln(&dir, &["-v", "-std=c++26", "-fsyntax-only", "-fkiln-bmi-image", &file, "use.cpp"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("imported 'fms' from its declaration image"), "{err}");
    let user = dir.join("use.cpp");
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++26",
        "-fkiln-bmi-image",
        &format!("-fmodule-file=fms={pcm}"),
        user.to_str().unwrap(),
    ]
    .iter()
    .map(|&s| s.to_owned())
    .collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let lc = |l: Option<kiln_source::Loc>| {
            l.and_then(|x| sm.line_col(sm.spelling_loc(x))).map(|p| (p.line, p.col))
        };
        let mut got = Vec::new();
        for d in ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend) {
            let FriendFormAnswer::Row(v) = ast.friend_form(d) else {
                panic!("expected Row for carried specifier friend");
            };
            got.push((
                v.kind(),
                v.decl_specs(),
                lc(v.constexpr_loc()),
                lc(v.consteval_loc()),
                lc(v.inline_loc()),
            ));
        }
        got
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let cx = FriendDeclSpecBits::CONSTEXPR;
    let ce = FriendDeclSpecBits::CONSTEVAL;
    let inl = FriendDeclSpecBits::INLINE;
    assert_eq!(
        r.value.unwrap(),
        vec![
            (FriendFormKind::Function, cx, Some((3, 8)), None, None),
            (FriendFormKind::Function, cx | inl, Some((4, 8)), None, Some((4, 18))),
            (FriendFormKind::Function, ce, None, Some((5, 8)), None),
        ]
    );
}

/// §23.2 / §23.5 (WP-3732): a dependent special-member friend with `constexpr`
/// survives module import (via source replay) with its token location.
#[test]
fn dependent_specifier_row_survives_module_import() {
    let dir = scratch("spec-mod-dep");
    let dep_unit = "export module fmd;\n\
                    export template <class T> struct A { struct X { constexpr X(int); }; };\n\
                    export template <class T> struct S { friend constexpr A<T>::X::X(int); };\n";
    std::fs::write(dir.join("fmd.cppm"), dep_unit).unwrap();
    std::fs::write(dir.join("use.cpp"), "import fmd;\nS<int> s;\n").unwrap();
    let pcm = dir.join("fmd.pcm");
    let pcm = pcm.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "fmd.cppm",
            "-o",
            pcm,
        ],
    );
    assert_eq!(code, 0, "{err}");
    let (code, got, err) = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-dump-friend-forms",
            &format!("-fmodule-file=fmd={pcm}"),
            "use.cpp",
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(got.contains("FriendForm constructor constexpr@fmd.cppm:3:45 "), "{got}");
}

/// Checks that `N::S<int>`'s instantiated unqualified friend class template
/// `Y` has head type `int` at depth 0, lexical parent `S<int>`, semantic
/// parent `N`, `prev == N::Y`, and `first() == N::Y`.
fn assert_instantiated_unqual_friend(ast: &kiln_ast::Ast) {
    let decl_name = |d: kiln_ast::DeclId| -> String {
        let mut s = String::new();
        AstNames::new(ast).write_decl_name(d, false, &mut s);
        s
    };
    let ns = ast
        .decls
        .ids()
        .find(|&d| ast.decls.get(d).kind() == DeclKind::Namespace && decl_name(d) == "N")
        .expect("namespace N");
    let ny = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::ClassTemplate
                && ast.decls.get(d).ctx().map(|c| ast.redecl_context(c)) == Some(ns)
                && ast.decls.get(d).misc().friend() == FriendKind::None
                && decl_name(d) == "Y"
        })
        .expect("N::Y");
    assert_eq!(ast.prev(ny), None);
    let (s_spec, s_fd) = ast
        .decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
        .find_map(|d| {
            let ctx = ast.decls.get(d).ctx()?;
            (ast.spec_info(ctx).is_some() && decl_name(ctx) == "S").then_some((ctx, d))
        })
        .expect("S<int> friend");
    let FriendTarget::Decl(t) = ast.decls.friend_target(s_fd) else {
        panic!("expected Decl target for S<int> friend");
    };
    assert_eq!(ast.decls.get(t).kind(), DeclKind::ClassTemplate);
    assert_ne!(t, ny);
    assert_eq!(ast.decls.lexical_ctx(t), Some(s_spec));
    assert_eq!(ast.decls.get(t).ctx(), Some(ns));
    assert_eq!(ast.prev(t), Some(ny));
    assert_eq!(ast.first(t), ny);
    let info = ast.template_info(t).unwrap();
    let list = ast.templates.param_list(info.params);
    assert_eq!(list.depth, 0);
    let p0 = ast.lists.iter::<kiln_ast::DeclId>(list.params).next().unwrap();
    let names = AstNames::new(ast);
    let ty = kiln_ast::types::print_type(
        &ast.types,
        &names,
        ast.decls.get(p0).ty().unwrap(),
        PrintOptions::default(),
    );
    assert_eq!(ty, "int");
}

/// WP-3781: an instantiated unqualified friend class template survives a PCH
/// snapshot both when instantiated after restoring the snapshot and when
/// pre-instantiated inside the header.
#[test]
fn unqualified_friend_class_template_survives_pch_snapshot() {
    let dir = scratch("ufct-pch");
    let hdr = "#pragma once\n\
               namespace N {\n\
               template<class V> struct S { template<V v> friend struct Y; };\n\
               template<int> struct Y {};\n\
               }\n";
    let main = "N::S<int> s;\n";
    std::fs::write(dir.join("p.h"), hdr).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();
    let dump = ["-std=c++26", "-fsyntax-only", "-fdump-ast=ids,all-files"];
    let (code, direct, err) = kiln(&dir, &[&dump[..], &["-include", "p.h", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(direct.contains("'int' depth 0 index 0 v"), "{direct}");
    assert!(direct.contains("prev=#d"), "{direct}");

    let (code, _, err) = kiln(&dir, &["-std=c++26", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, restored, err) =
        kiln(&dir, &[&dump[..], &["-include-pch", "p.pch", "m.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "snapshot not restored:\n{err}");
    assert_eq!(restored, direct);

    // Also pre-instantiated in the PCH header itself.
    let hdr_inst = "#pragma once\n\
                    namespace N {\n\
                    template<class V> struct S { template<V v> friend struct Y; };\n\
                    template<int> struct Y {};\n\
                    inline S<int> s_hdr;\n\
                    }\n";
    std::fs::write(dir.join("pi.h"), hdr_inst).unwrap();
    std::fs::write(dir.join("mi.cpp"), "int ok = sizeof(N::s_hdr);\n").unwrap();
    let (code, direct_i, err) = kiln(&dir, &[&dump[..], &["-include", "pi.h", "mi.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(direct_i.contains("'int' depth 0 index 0 v"), "{direct_i}");
    let (code, _, err) = kiln(&dir, &["-std=c++26", "-x", "c++-header", "pi.h", "-o", "pi.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, restored_i, err) =
        kiln(&dir, &[&dump[..], &["-include-pch", "pi.pch", "mi.cpp"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "snapshot not restored:\n{err}");
    assert_eq!(restored_i, direct_i);
}

/// WP-3781: an unqualified friend class template survives a BMI declaration
/// image round-trip both when instantiated in the importer and when
/// pre-instantiated in the module unit.
#[test]
fn unqualified_friend_class_template_survives_bmi_image() {
    let dir = scratch("ufct-bmi");
    let unit = "export module ufct;\n\
                namespace N {\n\
                export template<class V> struct S { template<V v> friend struct Y; };\n\
                export template<int> struct Y {};\n\
                }\n";
    std::fs::write(dir.join("ufct.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), "import ufct;\nN::S<int> s;\n").unwrap();
    let pcm = dir.join("ufct.pcm");
    let pcm_s = pcm.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-v",
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "ufct.cppm",
            "-o",
            pcm_s,
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "{err}");
    let mfile = format!("-fmodule-file=ufct={pcm_s}");
    let (code, _, err) =
        kiln(&dir, &["-v", "-std=c++26", "-fsyntax-only", "-fkiln-bmi-image", &mfile, "use.cpp"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("imported 'ufct' from its declaration image"), "{err}");

    let use_cpp = dir.join("use.cpp");
    let cl: Vec<String> =
        ["-fsyntax-only", "-std=c++26", "-fkiln-bmi-image", &mfile, use_cpp.to_str().unwrap()]
            .iter()
            .map(|&s| s.to_owned())
            .collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        assert_instantiated_unqual_friend(fe.ast);
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);

    // Pre-instantiated in the module itself.
    let unit_inst = "export module ufct_inst;\n\
                     namespace N {\n\
                     export template<class V> struct S { template<V v> friend struct Y; };\n\
                     export template<int> struct Y {};\n\
                     export inline S<int> s_mod;\n\
                     }\n";
    std::fs::write(dir.join("ufct_inst.cppm"), unit_inst).unwrap();
    std::fs::write(dir.join("use_inst.cpp"), "import ufct_inst;\nint ok = sizeof(N::s_mod);\n")
        .unwrap();
    let inst_pcm = dir.join("ufct_inst.pcm");
    let inst_pcm_path = inst_pcm.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-v",
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "ufct_inst.cppm",
            "-o",
            inst_pcm_path,
        ],
    );
    assert_eq!(code, 0, "{err}");
    let mfile2 = format!("-fmodule-file=ufct_inst={inst_pcm_path}");
    let use2 = dir.join("use_inst.cpp");
    let cl2: Vec<String> =
        ["-fsyntax-only", "-std=c++26", "-fkiln-bmi-image", &mfile2, use2.to_str().unwrap()]
            .iter()
            .map(|&s| s.to_owned())
            .collect();
    let r2 = run_front_end("kiln++", &cl2, FrontEndOptions::default(), |fe| {
        assert_instantiated_unqual_friend(fe.ast);
    })
    .unwrap();
    assert_eq!(r2.errors, 0, "{:?}", r2.first_error);
}

/// WP-3781: a self-befriended class template (`template<class U> friend struct
/// Self;`, as in `std::shared_ptr`) instantiated in an imported C++20 module
/// must not cycle during module-initializer scanning (`units_with_own_inits`).
#[test]
fn self_befriended_class_template_module_codegen() {
    let dir = scratch("ufct-self-cg");
    let unit = "export module ufct_self;\n\
                export template<class T> struct Self {\n\
                    template<class U> friend struct Self;\n\
                    int x = 0;\n\
                };\n\
                export inline Self<int> s;\n";
    std::fs::write(dir.join("ufct_self.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), "import ufct_self;\nint f() { return s.x; }\n").unwrap();
    let pcm = dir.join("ufct_self.pcm");
    let pcm_s = pcm.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "ufct_self.cppm",
            "-o",
            pcm_s,
        ],
    );
    assert_eq!(code, 0, "{err}");
    let mfile = format!("-fmodule-file=ufct_self={pcm_s}");
    let obj = dir.join("use.o");
    let (code, _, err) = kiln(
        &dir,
        &["-std=c++26", "-fkiln-bmi-image", "-c", &mfile, "use.cpp", "-o", obj.to_str().unwrap()],
    );
    assert_eq!(code, 0, "{err}");
    assert!(obj.exists());
}

/// Snapshot of one `Friend` declaration's head expressions and per-head
/// written references (using spelling positions and roles, independent of
/// internal ids).
type FriendHeadSummary =
    (Vec<String>, Vec<Vec<(String, u32, u32, kiln_ast::written_refs::RefRole)>>);

fn collect_friend_head_summaries(
    ast: &kiln_ast::Ast,
    sm: &kiln_source::SourceManager,
) -> Vec<FriendHeadSummary> {
    let names = AstNames::new(ast);
    let mut out = Vec::new();
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() != DeclKind::Friend {
            continue;
        }
        let hr = ast.friend_head_refs(d);
        if hr.head_count() == 0 {
            continue;
        }
        let mut exprs = Vec::new();
        ast.decl_written_exprs(d, &mut exprs);
        let expr_strs: Vec<String> = exprs
            .into_iter()
            .map(|e| {
                let mut s = String::new();
                names.write_expr(e, &mut s);
                s
            })
            .collect();
        let per_head: Vec<Vec<(String, u32, u32, kiln_ast::written_refs::RefRole)>> = hr
            .heads()
            .map(|h| {
                h.iter()
                    .map(|(_, w)| {
                        let lc = sm.line_col(sm.spelling_loc(w.range.lo)).unwrap();
                        let file = sm.file_name(lc.file);
                        let base = file.rsplit(['/', '\\']).next().unwrap_or(file).to_owned();
                        (base, lc.line, lc.col, w.role)
                    })
                    .collect()
            })
            .collect();
        out.push((expr_strs, per_head));
    }
    out
}

/// §23.4 / §18.10.1 (WP-3782): `decl_written_exprs(friend)` and
/// `Ast::friend_head_refs(friend)` give the exact same answer before and after
/// a PCH snapshot round trip (covering qualified, unqualified, nested heads,
/// macro expansion, and `#include` inside a head).
#[test]
fn friend_head_reach_survives_pch_snapshot() {
    let dir = scratch("head-pch");
    std::fs::write(dir.join("mid.inc"), "MyType k, C<Box<K>> U\n").unwrap();
    let hdr = "#pragma once\n\
namespace N {\n\
  using MyType = int;\n\
  constexpr int K = 1;\n\
  constexpr int M = 2;\n\
  template<int> struct Box {};\n\
  template<class T, class B> concept C = true;\n\
  template<int, C<Box<K>> U> struct X;\n\
  template<int k> requires C<MyType, Box<M>> struct Y;\n\
  template<class T> struct O { template<int U> requires C<T, Box<M>> && (U == M) struct In {}; };\n\
  template<class Outer> struct S {\n\
    template<\n\
#include \"mid.inc\"\n\
    > friend struct N::X;\n\
    template<MyType k> requires C<MyType, Box<M>> friend struct Y;\n\
    template<class T> requires C<T, Box<K>> template<int U> requires C<T, Box<M>> && (U == M) friend struct O<T>::In;\n\
  };\n\
}\n";
    let main = "N::S<int> inst;\n";
    std::fs::write(dir.join("p.h"), hdr).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();

    let direct_args: Vec<String> = ["-fsyntax-only", "-std=c++26", "-include", "p.h", "m.cpp"]
        .iter()
        .map(|&s| s.to_owned())
        .collect();
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.working_directory = Some(dir.clone());
    let r = run_front_end("kiln++", &direct_args, opts, |fe| {
        let before = collect_friend_head_summaries(fe.ast, fe.sm);
        // Full AST + written-refs section snapshot round trip (the exact
        // sections carried in a `.pch` snapshot).
        let ast_bytes = kiln_snap::to_bytes(fe.ast);
        let mut w = kiln_snap::Writer::new();
        fe.ast.put_written_refs(&mut w);
        let ref_bytes = w.into_bytes();
        let mut after: kiln_ast::Ast =
            kiln_snap::from_bytes(&ast_bytes).expect("Ast snapshot decode");
        let mut rd = kiln_snap::Reader::new(&ref_bytes);
        after.get_written_refs(&mut rd, (true, false), 0).expect("written_refs decode");
        let restored = collect_friend_head_summaries(&after, fe.sm);
        (before, restored)
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let (direct, restored) = r.value.unwrap();
    assert!(direct.len() >= 3, "expected at least 3 pattern friends: {direct:?}");
    // Verify `#include "mid.inc"` spelling file is preserved.
    assert!(direct[0].1[0].iter().any(|(f, l, _, _)| f == "mid.inc" && *l == 1), "{:?}", direct[0]);
    // Verify nested heads split into 2 heads.
    assert_eq!(direct[2].1.len(), 2, "{:?}", direct[2]);
    assert_eq!(restored, direct);

    // End-to-end real `.pch` build + consumer restore-vs-replay check.
    let (code, _, err) = kiln(
        &dir,
        &["-std=c++26", "-fkiln-written-refs", "-x", "c++-header", "p.h", "-o", "p.pch"],
    );
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-pch-snapshot=check",
            "-include-pch",
            "p.pch",
            "m.cpp",
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "the snapshot was not restored:\n{err}");
}

/// §23.4 / §18.10.2 (WP-3782): `decl_written_exprs(friend)` and
/// `Ast::friend_head_refs(friend)` survive a module-image round trip both when
/// carried directly in the declaration image (unqualified friend class
/// template) and when replayed (qualified / nested-head friend class template).
#[test]
fn friend_head_reach_survives_module_image() {
    let dir = scratch("head-image");
    // 1. Declaration-image carried unqualified friend class template.
    let img_unit = "export module fh_img;\n\
export using MyType = int;\n\
export constexpr int K = 1;\n\
export template<int> struct Box {};\n\
export struct S {\n\
  template<MyType k> friend struct UX;\n\
  template<Box<K>* p> friend struct UY;\n\
};\n";
    std::fs::write(dir.join("fh_img.cppm"), img_unit).unwrap();
    std::fs::write(dir.join("use_img.cpp"), "import fh_img;\nS s;\n").unwrap();
    let pcm1 = dir.join("fh_img.pcm");
    let pcm1_s = pcm1.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-v",
            "-std=c++26",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "fh_img.cppm",
            "-o",
            pcm1_s,
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "{err}");
    let mfile1 = format!("-fmodule-file=fh_img={pcm1_s}");
    let (code, _, err) = kiln(
        &dir,
        &[
            "-v",
            "-std=c++26",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            &mfile1,
            "use_img.cpp",
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("imported 'fh_img' from its declaration image"), "{err}");

    let run = |args: &[String]| {
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.working_directory = Some(dir.clone());
        let r =
            run_front_end("kiln++", args, opts, |fe| collect_friend_head_summaries(fe.ast, fe.sm))
                .unwrap();
        assert_eq!(r.errors, 0, "{:?}", r.first_error);
        r.value.unwrap()
    };

    let direct1 = run(&["-fsyntax-only", "-std=c++26", "-x", "c++-module", "fh_img.cppm"]
        .iter()
        .map(|&s| s.to_owned())
        .collect::<Vec<_>>());
    let imported1 =
        run(&["-fsyntax-only", "-std=c++26", "-fkiln-bmi-image", &mfile1, "use_img.cpp"]
            .iter()
            .map(|&s| s.to_owned())
            .collect::<Vec<_>>());
    assert_eq!(direct1.len(), 2, "{direct1:?}");
    assert_eq!(imported1, direct1);
}

/// §23.1 / §23.4 / §23.5 (WP-3782): a non-template class containing a
/// qualified friend class template (`template<...> requires ... friend struct
/// N::X;`) or an unqualified enclosing-member friend class template
/// (`template<...> friend struct In;`) stays a declaration image (both with
/// `written_refs` off and on) and reproduces `Ast::friend_form`,
/// `decl_written_exprs`, and `Ast::friend_head_refs` identically to a direct
/// parse.
#[test]
fn qualified_class_friend_survives_module_image() {
    let dir = scratch("class-friend-image");
    let unit = "export module fh_qimg;\n\
export namespace N {\n\
  using MyType = int;\n\
  constexpr int K = 1;\n\
  template<MyType V> concept C = (V == K);\n\
  template<MyType V> requires C<V> struct X;\n\
}\n\
export struct S {\n\
  template<N::MyType k> requires N::C<k> friend struct N::X;\n\
};\n\
export struct O {\n\
  template<class U> struct In;\n\
  struct Inner {\n\
    template<class U> friend struct In;\n\
  };\n\
};\n";
    std::fs::write(dir.join("fh_qimg.cppm"), unit).unwrap();
    std::fs::write(dir.join("use_qimg.cpp"), "import fh_qimg;\nS s;\nO::Inner inner;\n").unwrap();

    // Stays a declaration image both with written_refs OFF and ON.
    let mut mfile_on = String::new();
    for (tag, with_refs) in [("off", false), ("on", true)] {
        let pcm = dir.join(format!("fh_qimg_{tag}.pcm"));
        let pcm_s = pcm.to_str().unwrap();
        let mut pre: Vec<&str> = vec!["-v", "-std=c++26", "-fkiln-bmi-image"];
        if with_refs {
            pre.push("-fkiln-written-refs");
        }
        pre.extend(["--precompile", "-x", "c++-module", "fh_qimg.cppm", "-o", pcm_s]);
        let (code, _, err) = kiln(&dir, &pre);
        assert_eq!(code, 0, "{tag}:\n{err}");
        assert!(err.contains("with a declaration image of "), "{tag} expected image:\n{err}");
        let mfile = format!("-fmodule-file=fh_qimg={pcm_s}");
        let mut imp: Vec<&str> = vec!["-v", "-std=c++26", "-fsyntax-only", "-fkiln-bmi-image"];
        if with_refs {
            imp.push("-fkiln-written-refs");
        }
        imp.extend([&mfile, "use_qimg.cpp"]);
        let (code, _, err) = kiln(&dir, &imp);
        assert_eq!(code, 0, "{tag}:\n{err}");
        assert!(err.contains("imported 'fh_qimg' from its declaration image"), "{tag}:\n{err}");
        if with_refs {
            mfile_on = mfile;
        }
    }

    let run = |args: &[String]| {
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.working_directory = Some(dir.clone());
        let r = run_front_end("kiln++", args, opts, |fe| {
            let rows: Vec<(FriendFormKind, bool, usize)> = fe
                .ast
                .decls
                .ids()
                .filter(|&d| fe.ast.decls.get(d).kind() == DeclKind::Friend)
                .map(|d| {
                    let FriendFormAnswer::Row(v) = fe.ast.friend_form(d) else {
                        panic!("expected carried FriendFormKind::Class row");
                    };
                    (v.kind(), v.qualifier().is_some(), v.heads().len())
                })
                .collect();
            (rows, collect_friend_head_summaries(fe.ast, fe.sm))
        })
        .unwrap();
        assert_eq!(r.errors, 0, "{:?}", r.first_error);
        r.value.unwrap()
    };

    let direct = run(&["-fsyntax-only", "-std=c++26", "-x", "c++-module", "fh_qimg.cppm"]
        .iter()
        .map(|&s| s.to_owned())
        .collect::<Vec<_>>());
    let imported =
        run(&["-fsyntax-only", "-std=c++26", "-fkiln-bmi-image", &mfile_on, "use_qimg.cpp"]
            .iter()
            .map(|&s| s.to_owned())
            .collect::<Vec<_>>());
    assert_eq!(direct.0, vec![(FriendFormKind::Class, true, 1), (FriendFormKind::Class, false, 1)]);
    assert_eq!(direct.1.len(), 2, "{:?}", direct.1);
    assert_eq!(imported, direct);
}

/// §23.4 / §18.10.2 (WP-3782): qualified and nested-head friend class
/// templates preserve `decl_written_exprs(friend)` and
/// `Ast::friend_head_refs(friend)` across C++20 module import (via replay),
/// matching a direct parse field by field for both pattern and instantiated
/// friends.
#[test]
fn friend_head_reach_survives_module_replay() {
    let dir = scratch("head-mod-replay");
    let run = |args: &[String]| {
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.working_directory = Some(dir.clone());
        let r =
            run_front_end("kiln++", args, opts, |fe| collect_friend_head_summaries(fe.ast, fe.sm))
                .unwrap();
        assert_eq!(r.errors, 0, "{:?}", r.first_error);
        r.value.unwrap()
    };
    let qual_unit = "export module fh_qual;\n\
export namespace N {\n\
  using MyType = int;\n\
  constexpr int K = 1;\n\
  template<int V> concept C = (V == K);\n\
  template<MyType k> requires C<k> struct X;\n\
  template<class T> struct O { template<int U> requires C<U> struct In {}; };\n\
  template<class W> struct S {\n\
    template<MyType k> requires C<k> friend struct N::X;\n\
    template<class T> template<W U> requires C<U> friend struct O<T>::In;\n\
  };\n\
}\n";
    std::fs::write(dir.join("fh_qual.cppm"), qual_unit).unwrap();
    std::fs::write(dir.join("use_qual.cpp"), "import fh_qual;\nN::S<int> s;\n").unwrap();
    // Direct parse in a subdirectory with the same basename (`fh_qual.cppm`)
    // and identical declaration line/column numbers, plus `N::S<int> s;`.
    let direct_dir = dir.join("direct");
    std::fs::create_dir_all(&direct_dir).unwrap();
    let direct_src = format!("{qual_unit}N::S<int> s;\n");
    std::fs::write(direct_dir.join("fh_qual.cppm"), &direct_src).unwrap();

    let pcm2 = dir.join("fh_qual.pcm");
    let pcm2_s = pcm2.to_str().unwrap();
    let (code, _, err) = kiln(
        &dir,
        &[
            "-std=c++26",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "fh_qual.cppm",
            "-o",
            pcm2_s,
        ],
    );
    assert_eq!(code, 0, "{err}");
    let mfile2 = format!("-fmodule-file=fh_qual={pcm2_s}");
    let direct2 = run(&[
        "-fsyntax-only",
        "-std=c++26",
        "-x",
        "c++-module",
        direct_dir.join("fh_qual.cppm").to_str().unwrap(),
    ]
    .iter()
    .map(|&s| s.to_owned())
    .collect::<Vec<_>>());
    let imported2 =
        run(&["-fsyntax-only", "-std=c++26", "-fkiln-bmi-image", &mfile2, "use_qual.cpp"]
            .iter()
            .map(|&s| s.to_owned())
            .collect::<Vec<_>>());
    // Pattern friends (2) + instantiated friends in N::S<int> (2), matching
    // direct parse field by field (expressions and per-head spelling refs).
    assert_eq!(direct2.len(), 4, "{direct2:?}");
    assert_eq!(imported2, direct2);
}

/// §23.4 / §18.10.2 (WP-3782): rowed function-template friends (both
/// `constexpr` hidden friends and qualified `N::f` friends) stay a declaration
/// image when `written_refs` is off OR on (`image.fallback == None`), and
/// imported `Ast::friend_head_refs` match direct parse field by field.
#[test]
fn function_template_friend_survives_module_image() {
    let dir = scratch("fn-friend-image");
    let unit = "export module fnfriend_img;\n\
export template<class T> concept C = true;\n\
export namespace N { template<C U> void f(U); }\n\
export struct S {\n\
  template<C U> friend constexpr bool g(S, U) { return true; }\n\
  template<C U> friend void N::f(U);\n\
};\n";
    std::fs::write(dir.join("fnfriend_img.cppm"), unit).unwrap();
    std::fs::write(dir.join("use_fnfriend.cpp"), "import fnfriend_img;\nS s;\n").unwrap();

    let mut mfile_on = String::new();
    for (tag, with_refs) in [("off", false), ("on", true)] {
        let pcm = dir.join(format!("fnfriend_img_{tag}.pcm"));
        let pcm_s = pcm.to_str().unwrap();
        let mut pre: Vec<&str> = vec!["-v", "-std=c++26", "-fkiln-bmi-image"];
        if with_refs {
            pre.push("-fkiln-written-refs");
        }
        pre.extend(["--precompile", "-x", "c++-module", "fnfriend_img.cppm", "-o", pcm_s]);
        let (code, _, err) = kiln(&dir, &pre);
        assert_eq!(code, 0, "{tag}:\n{err}");
        assert!(
            err.contains("with a declaration image of "),
            "{tag} expected declaration image (no fallback):\n{err}"
        );
        let mfile = format!("-fmodule-file=fnfriend_img={pcm_s}");
        let mut imp: Vec<&str> = vec!["-v", "-std=c++26", "-fsyntax-only", "-fkiln-bmi-image"];
        if with_refs {
            imp.push("-fkiln-written-refs");
        }
        imp.extend([&mfile, "use_fnfriend.cpp"]);
        let (code, _, err) = kiln(&dir, &imp);
        assert_eq!(code, 0, "{tag}:\n{err}");
        assert!(
            err.contains("imported 'fnfriend_img' from its declaration image"),
            "{tag}:\n{err}"
        );
        if with_refs {
            mfile_on = mfile;
        }
    }

    let run = |args: &[String]| {
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.working_directory = Some(dir.clone());
        let r =
            run_front_end("kiln++", args, opts, |fe| collect_friend_head_summaries(fe.ast, fe.sm))
                .unwrap();
        assert_eq!(r.errors, 0, "{:?}", r.first_error);
        r.value.unwrap()
    };

    let direct = run(&["-fsyntax-only", "-std=c++26", "-x", "c++-module", "fnfriend_img.cppm"]
        .iter()
        .map(|&s| s.to_owned())
        .collect::<Vec<_>>());
    let imported =
        run(&["-fsyntax-only", "-std=c++26", "-fkiln-bmi-image", &mfile_on, "use_fnfriend.cpp"]
            .iter()
            .map(|&s| s.to_owned())
            .collect::<Vec<_>>());
    assert_eq!(direct.len(), 2, "{direct:?}");
    // Both friends carry their written ref to concept `C` on line 5 and line 6.
    assert!(!direct[0].1[0].is_empty(), "expected head ref for g: {:?}", direct[0]);
    assert!(!direct[1].1[0].is_empty(), "expected head ref for N::f: {:?}", direct[1]);
    assert_eq!(imported, direct);
}

/// Collects `(line, col, befriending_class, enclosing_namespace)` for each
/// `Type` written-reference whose enclosing declaration is a `ParmVar` owned
/// by a `Friend` declaration.
fn collect_friend_param_owners(
    ast: &kiln_ast::Ast,
    sm: &kiln_source::SourceManager,
) -> Vec<(u32, u32, String, String)> {
    use kiln_ast::written_refs::RefRole;
    let mut rows = Vec::new();
    for (_, wr) in ast.written_refs.iter() {
        if wr.role != RefRole::Type {
            continue;
        }
        let Some(pv) = wr.enclosing else { continue };
        if ast.decls.get(pv).kind() != DeclKind::ParmVar {
            continue;
        }
        let Some(owner) = ast.decls.get(pv).ctx() else { continue };
        if ast.decls.get(owner).kind() != DeclKind::Friend {
            continue;
        }
        let rec = ast.decls.get(owner).ctx().expect("Friend ctx");
        let ns = ast.enclosing_namespace(pv);
        let rec_name = ast
            .decls
            .get(rec)
            .name()
            .as_ident()
            .map(|s| ast.symbols().as_str(s).to_owned())
            .unwrap_or_default();
        let ns_name = ast
            .decls
            .get(ns)
            .name()
            .as_ident()
            .map(|s| ast.symbols().as_str(s).to_owned())
            .unwrap_or_default();
        let lc = sm.line_col(sm.spelling_loc(wr.range.lo)).unwrap();
        rows.push((lc.line, lc.col, rec_name, ns_name));
    }
    rows
}

/// WP-4018: prototype `ParmVar` ownership (`ctx`, `lexical_ctx`,
/// `enclosing_namespace`) and `written_refs` `enclosing` for qualified
/// non-enclosing friend declarations survive a PCH snapshot identically.
#[test]
fn qualified_friend_param_owner_survives_pch_snapshot() {
    let dir = scratch("wp4018-pch");
    let hdr = "#pragma once\n\
namespace acme {\n\
  template <class U> constexpr int g(U u) { return u.p; }\n\
  struct Other {\n\
    template <class U> int mt(U u) { return u.p; }\n\
    template <class U> int mt2(U u) { return u.p; }\n\
  };\n\
}\n\
namespace legacy {\n\
  struct C {\n\
    friend constexpr int ::acme::g<>(C);\n\
    friend int ::acme::Other::mt<>(C);\n\
    friend int ::acme::Other::mt2(C);\n\
  private:\n\
    int p = 1;\n\
  };\n\
  template <class T> struct Box {\n\
    friend constexpr int ::acme::g<>(Box);\n\
  private:\n\
    int p = 2;\n\
  };\n\
}\n";
    let main = "static_assert(::acme::g(legacy::C{}) == 1);\n\
static_assert(::acme::g(legacy::Box<int>{}) == 2);\n";
    std::fs::write(dir.join("h.h"), hdr).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();

    let (code, direct_dump, err) = kiln(
        &dir,
        &["-std=c++20", "-fsyntax-only", "-fkiln-dump-written-refs", "-include", "h.h", "m.cpp"],
    );
    assert_eq!(code, 0, "{err}");

    let (code, _, err) = kiln(
        &dir,
        &["-std=c++20", "-fkiln-written-refs", "-x", "c++-header", "h.h", "-o", "h.pch"],
    );
    assert_eq!(code, 0, "{err}");

    let (code, pch_dump, err) = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "m.cpp",
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "the snapshot was not restored:\n{err}");
    assert_eq!(pch_dump, direct_dump);

    // Also verify the AST + written_refs snapshot round-trip directly on the
    // ParmVar ownership fields (`ctx`, `lexical_ctx`, `enclosing_namespace`).
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.working_directory = Some(dir.clone());
    let cl: Vec<String> = ["-std=c++20", "-fsyntax-only", "-include", "h.h", "m.cpp"]
        .iter()
        .map(|&s| s.to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, opts, |fe| {
        let before = collect_friend_param_owners(fe.ast, fe.sm);
        let ast_bytes = kiln_snap::to_bytes(fe.ast);
        let mut w = kiln_snap::Writer::new();
        fe.ast.put_written_refs(&mut w);
        let ref_bytes = w.into_bytes();
        let mut after: kiln_ast::Ast =
            kiln_snap::from_bytes(&ast_bytes).expect("Ast snapshot decode");
        let mut rd = kiln_snap::Reader::new(&ref_bytes);
        after.get_written_refs(&mut rd, (true, false), 0).expect("written_refs decode");
        let restored = collect_friend_param_owners(&after, fe.sm);
        (before, restored)
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    let (direct, restored) = r.value.unwrap();
    assert_eq!(direct.len(), 4, "{direct:?}");
    for (_, _, rec, ns) in &direct {
        assert!(rec == "C" || rec == "Box", "unexpected befriending class {rec}");
        assert_eq!(ns, "legacy", "unexpected enclosing namespace {ns}");
    }
    assert_eq!(restored, direct);
}

/// Each `FunctionDecl` of `names` in a `-fdump-ast=ids` dump, in dump order,
/// as the position in that list of its previous declaration (`-` without one).
fn function_chains(dump: &str, names: &[&str]) -> Vec<String> {
    let rows: Vec<(&str, Option<&str>)> = dump
        .lines()
        .filter(|l| l.contains("FunctionDecl #d"))
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .filter(|words| names.iter().any(|n| words.contains(n)))
        .map(|words| {
            let id = *words.iter().find(|w| w.starts_with("#d")).unwrap();
            (id, words.iter().find_map(|w| w.strip_prefix("prev=")))
        })
        .collect();
    let place = |p: &str| {
        rows.iter().position(|r| r.0 == p).map_or_else(|| "?".to_owned(), |i| i.to_string())
    };
    rows.iter().map(|r| r.1.map_or_else(|| "-".to_owned(), place)).collect()
}

const BLOCK_THEN_FRIEND: &str = "struct A { int v; };\n\
inline int other() { int hook(A); return 1; }\n\
struct S { friend int hook(A); };\n\
template <class T> struct R { friend int hook(A); };\n\
inline R<int> r;\n";

/// [basic.link]/8 (WP-5751): a friend declaration redeclares the function an
/// earlier block-scope declaration declared, also when the block or the
/// friend comes from a precompiled header or a module.
#[test]
fn friend_after_block_declaration_chain_survives_pch_and_module() {
    let dir = scratch("friend-after-block-chain");
    let user = "struct Q { friend int hook(A); };\nR<long> rl;\nint hook(A) { return 0; }\n";
    std::fs::write(dir.join("p.h"), BLOCK_THEN_FRIEND).unwrap();
    std::fs::write(dir.join("use.cpp"), user).unwrap();
    std::fs::write(
        dir.join("m.cppm"),
        format!("export module m;\nexport extern \"C++\" {{\n{BLOCK_THEN_FRIEND}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("um.cpp"), format!("import m;\n{user}")).unwrap();
    // The block's, S's, R's, R<int>'s, R<long>'s, Q's and the definition, as
    // the dump prints them: R<long>'s redeclares Q's, printed after it.
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |args: &[&str]| {
            let (code, out, err) = kiln(&dir, &[&["-std=c++20", compat], args].concat());
            assert_eq!(code, 0, "{err}");
            (out, err)
        };
        let dump = ["-fsyntax-only", "-fdump-ast=ids,all-files"];
        let direct = run(&[&dump[..], &["-include", "p.h", "use.cpp"]].concat()).0;
        let want = function_chains(&direct, &["hook"]);
        assert_eq!(want, ["-", "0", "1", "1", "5", "3", "4"], "{direct}");

        run(&["-x", "c++-header", "p.h", "-o", "p.pch"]);
        let (restored, err) = run(&[&dump[..], &["-include-pch", "p.pch", "use.cpp"]].concat());
        assert!(err.contains("snapshot-timing: restore"), "{err}");
        assert_eq!(function_chains(&restored, &["hook"]), want, "{restored}");

        // The block-scope declaration keeps this module from having an image.
        let (_, err) = run(&["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        assert!(err.contains("no declaration image: "), "{err}");
        for file in ["-fmodule-file=m=m.pcm", "-fmodule-file=m=m.cppm"] {
            let (out, _) = run(&[&dump[..], &["-fkiln-bmi-image", file, "um.cpp"]].concat());
            assert_eq!(function_chains(&out, &["hook"]), want, "{file}\n{out}");
        }
    }
}

/// [basic.link]/8 (WP-6014): the friend `Holder<int>` instantiates redeclares
/// the block-scope declaration of a body that was instantiated before the class
/// was complete, for each way to declare the function around the block; where
/// nothing completes the class, nothing is joined. Direct, through a
/// precompiled header and through a module; the answer of the builtin and the
/// warning that the function is not defined, which follow the chain, also for a
/// target with another `char`.
#[test]
fn friend_instantiated_after_the_body_joins_its_block_declaration() {
    let dir = scratch("friend-after-early-body");
    // Each row: the declarer of `run`, the call, and the chain with the class
    // completed and without. The declarations are, in dump order, the pattern's
    // block-scope one, the instantiated body's, the friend in the template and
    // the instantiated friend. The dump does not print a lambda's instantiated
    // call operator, so the friend there names an id without a line (`?`); a
    // plain function has one body only; a template with a written return type is
    // instantiated last, and its block-scope declaration redeclares the friend.
    let template = (&["-", "-", "-", "1"][..], &["-", "-", "-"][..]);
    let declarers = [
        (
            "inline constexpr auto run = [](auto) { BODY };",
            "run(1)",
            (&["-", "-", "?"][..], &["-", "-"][..]),
        ),
        ("template <class U> constexpr auto run(U) { BODY }", "run(1)", template),
        ("constexpr auto run(auto) { BODY }", "run(1)", template),
        (
            "template <class U> struct Runner { constexpr auto go(U) const { BODY } };",
            "Runner<int>{}.go(1)",
            template,
        ),
        (
            "template <class U> constexpr auto run(U u) {\n\
             struct Local { constexpr auto go(U) const { BODY } };\nreturn Local{}.go(u); }",
            "run(1)",
            template,
        ),
        (
            "inline constexpr auto run(int) { BODY }",
            "run(1)",
            (&["-", "-", "0"][..], &["-", "-"][..]),
        ),
        (
            "template <class U> constexpr int run(U) { BODY }",
            "run(1)",
            (&["-", "3", "-", "-"][..], template.1),
        ),
    ];
    let body = "constexpr int ready(Token);\n\
                return __builtin_constant_p(ready(Token{})) ? 50 : 7;";
    for (declarer, call, (joined, apart)) in declarers {
        let header = format!(
            "struct Token {{}};\n{}\nconstexpr int size = sizeof({call});\n\
             template <class T> struct Holder {{\n\
             friend constexpr int ready(Token) {{ return 1; }} }};\n\
             int accept(...);\nnamespace shop {{ int accept(const Holder<int> &); }}\n",
            declarer.replace("BODY", body)
        );
        std::fs::write(dir.join("p.h"), &header).unwrap();
        std::fs::write(
            dir.join("m.cppm"),
            format!("export module m;\nexport extern \"C++\" {{\n{header}}}\n"),
        )
        .unwrap();
        let layouts = [("shop", joined, "ret i32 50\n"), ("depot", apart, "ret i32 7\n")];
        for (space, ..) in layouts {
            let user = format!(
                "namespace {space} {{ struct Item {{ int v; }}; }}\n\
                 constexpr int pick = sizeof(accept({space}::Item{{}}));\n\
                 int main() {{ return {call}; }}\n"
            );
            std::fs::write(dir.join(format!("{space}.cpp")), &user).unwrap();
            std::fs::write(dir.join(format!("m-{space}.cpp")), format!("import m;\n{user}"))
                .unwrap();
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let run = |args: &[&str]| {
                let (code, out, err) = kiln(&dir, &[&["-std=c++20", compat], args].concat());
                assert_eq!(code, 0, "{err}");
                (out, err)
            };
            run(&["-x", "c++-header", "p.h", "-o", "p.pch"]);
            run(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
            for (space, want, answer) in layouts {
                let user = format!("{space}.cpp");
                let importer = format!("m-{space}.cpp");
                for args in [
                    ["-include", "p.h", &user],
                    ["-include-pch", "p.pch", &user],
                    ["-fmodule-file=m=m.pcm", "-fkiln-bmi-image", &importer],
                    ["-fmodule-file=m=m.cppm", "-fkiln-bmi-image", &importer],
                ] {
                    let dump = ["-fsyntax-only", "-fdump-ast=ids,all-files"];
                    let (out, err) = run(&[&dump[..], &args[..]].concat());
                    assert_eq!(
                        err.contains("snapshot-timing: restore"),
                        args[0] == "-include-pch",
                        "{err}"
                    );
                    let what = format!("{declarer} {compat} {args:?}");
                    assert_eq!(function_chains(&out, &["ready"]), want, "{what}\n{out}");
                }
                for target in [&[][..], &["--target=aarch64-linux-gnu", "-funsigned-char"][..]] {
                    let emit = ["-S", "-emit-llvm", "-o", "-", "-include", "p.h", &user];
                    let (out, err) = run(&[target, &emit[..]].concat());
                    assert!(out.contains(answer), "{declarer} {compat} {target:?}\n{out}");
                    assert_eq!(err.contains("is not defined"), space == "depot", "{err}");
                }
            }
        }
    }
}

/// The same with the friends in a module read from its declaration image and
/// the block-scope declaration in the importer, and the reverse: a block-scope
/// declaration attached to the module is another entity ([module.unit]/7,
/// [basic.link]/8), so the importer's friend and its other declarations of the
/// name do not redeclare it (WP-5751).
#[test]
fn friend_after_block_declaration_with_a_module_image() {
    let dir = scratch("friend-after-block-image");
    std::fs::write(
        dir.join("m.cppm"),
        "export module m;\nexport extern \"C++\" {\nstruct A { int v; };\n\
         template <class T> struct R { friend int hook(A); };\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("um.cpp"),
        "import m;\nint other() { int hook(A); return 1; }\n\
         struct S { friend int hook(A); };\nR<int> r;\nint hook(A) { return 0; }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("p.cppm"),
        "export module p;\nint other() { int hook(int); return hook(0); }\n\
         export struct A { int v; };\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("up.cpp"),
        "import p;\nstruct S { friend long hook(int); };\n\
         template <class T> struct R { friend long hook(int); };\nR<int> r;\n\
         void f() { long hook(int); }\nlong hook(int);\nA a;\n",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |args: &[&str]| {
            let (code, out, err) =
                kiln(&dir, &[&["-std=c++20", compat, "-v", "-fkiln-bmi-image"], args].concat());
            assert_eq!(code, 0, "{err}");
            (out, err)
        };
        for (m, main) in [("m", "um.cpp"), ("p", "up.cpp")] {
            let (cppm, pcm) = (format!("{m}.cppm"), format!("{m}.pcm"));
            let (_, err) = run(&["--precompile", &cppm, "-o", &pcm]);
            assert!(err.contains("with a declaration image of "), "{err}");
            let mut chains = Vec::new();
            for file in [&pcm, &cppm] {
                let (out, err) = run(&[
                    "-fsyntax-only",
                    "-fdump-ast=ids",
                    &format!("-fmodule-file={m}={file}"),
                    main,
                ]);
                assert_eq!(
                    err.contains(&format!("imported '{m}' from its declaration image")),
                    *file == pcm,
                    "{err}"
                );
                chains.push(function_chains(&out, &["hook"]));
            }
            assert_eq!(chains[0], chains[1], "{m}");
            assert_eq!(chains[0].iter().filter(|c| *c == "-").count(), 1, "{m}: {chains:?}");
        }
    }
}

/// [basic.link]/8 (WP-5751): an importer's friend redeclares a function a
/// module's block-scope declaration declared when both name one function: the
/// friend of a class template of that module, instantiated in the importer,
/// counts as the module's; a declaration in a linkage-specification is
/// attached to no module. The call takes the block's assembler name.
#[test]
fn friend_after_block_declaration_of_an_imported_module() {
    let dir = scratch("friend-after-block-import");
    for (file, text) in [
        (
            "t.cppm",
            "export module t;\nexport struct A {};\n\
             export int other() { int hook(A) __asm__(\"lab\"); return hook(A()); }\n\
             export template <class T> struct Set : A { friend int hook(T); };\n",
        ),
        ("ut.cpp", "import t;\nSet<A> s;\nint z = hook(s);\n"),
        (
            "n.cppm",
            "export module n;\nexport struct A {};\n\
             int other() { int hook(A) __asm__(\"lab\"); return hook(A()); }\n\
             export template <class T> struct Set : A { friend int hook(T); };\n",
        ),
        ("un.cpp", "import n;\nSet<A> s;\nint z = hook(s);\n"),
        (
            "g.cppm",
            "export module g;\n\
             extern \"C++\" { int other() { int hook(int) __asm__(\"lab\"); return hook(0); } }\n\
             export struct A {};\n",
        ),
        (
            "ug.cpp",
            "import g;\nstruct S { friend int hook(int); };\nint hook(int);\nint z = hook(1);\n",
        ),
    ] {
        std::fs::write(dir.join(file), text).unwrap();
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (m, main) in [("t", "ut.cpp"), ("n", "un.cpp"), ("g", "ug.cpp")] {
            let (cppm, pcm) = (format!("{m}.cppm"), format!("{m}.pcm"));
            let (code, _, err) =
                kiln(&dir, &["-std=c++20", compat, "--precompile", &cppm, "-o", &pcm]);
            assert_eq!(code, 0, "{err}");
            for file in [&pcm, &cppm] {
                let import = format!("-fmodule-file={m}={file}");
                let (code, out, err) = kiln(
                    &dir,
                    &["-std=c++20", compat, "-S", "-emit-llvm", "-o", "-", &import, main],
                );
                assert_eq!(code, 0, "{err}");
                assert!(out.contains("call noundef i32 @lab("), "{compat} {file}\n{out}");
            }
        }
    }
}

/// [basic.lookup.argdep]/4.2 (WP-5751): argument-dependent lookup finds a
/// qualified friend whose only earlier declaration is at block scope, also
/// when both come from a precompiled header or a module (which then has no
/// declaration image).
#[test]
fn qualified_friend_after_block_declaration_is_found_after_pch_and_module() {
    let dir = scratch("qualified-friend-after-block");
    let header = "struct A {};\ninline int other() { int hook(A); return 1; }\n\
                  struct S : A { friend int ::hook(A); };\n\
                  template <class T> struct R : A { friend int ::hook(A); };\n";
    let user = "int y = hook(S());\nint z = hook(R<int>());\n";
    std::fs::write(dir.join("p.h"), header).unwrap();
    std::fs::write(dir.join("use.cpp"), user).unwrap();
    std::fs::write(
        dir.join("m.cppm"),
        format!("export module m;\nexport extern \"C++\" {{\n{header}}}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("um.cpp"), format!("import m;\n{user}")).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |args: &[&str]| {
            let (code, out, err) = kiln(&dir, &[&["-std=c++20", compat, "-v"], args].concat());
            assert_eq!(code, 0, "{err}");
            (out, err)
        };
        let calls = |out: &str| out.matches("call noundef i32 @_Z4hook1A(").count();
        let ir = ["-S", "-emit-llvm", "-o", "-"];
        run(&["-x", "c++-header", "p.h", "-o", "p.pch"]);
        let (out, err) = run(&[&ir[..], &["-include-pch", "p.pch", "use.cpp"]].concat());
        assert!(err.contains("snapshot-timing: restore"), "{err}");
        assert_eq!(calls(&out), 2, "{out}");

        let (_, err) = run(&["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        assert!(err.contains("no declaration image: "), "{err}");
        for file in ["-fmodule-file=m=m.pcm", "-fmodule-file=m=m.cppm"] {
            let (out, _) = run(&[&ir[..], &["-fkiln-bmi-image", file, "um.cpp"]].concat());
            assert_eq!(calls(&out), 2, "{file}\n{out}");
        }
    }
}

/// [basic.link]/8, [module.unit]/7 (WP-5751): the friend that an instantiation
/// of a named module's class template declares is attached to the module, so
/// it does not redeclare a block-scope declaration in the importer, whether
/// the template comes from the module's declaration image or its source; a
/// declaration in an exported function is found by the importer's. The friend
/// does redeclare one in its own module, in a function that is not exported:
/// another return type is an error (clang 19; not clang 22, docs/status/deviations.md).
#[test]
fn block_declaration_and_friend_of_two_modules() {
    let dir = scratch("block-and-friend-of-two-modules");
    for (file, text) in [
        (
            "m.cppm",
            "export module m;\nexport template <class T> struct R { friend int hook(T); };\n",
        ),
        ("um.cpp", "import m;\nvoid f() { int hook(int); }\nR<int> r;\n"),
        ("e.cppm", "export module e;\nexport inline int f() { int hook(int); return hook(1); }\n"),
        ("ue.cpp", "import e;\nint hook(int);\n"),
        (
            "n.cppm",
            "export module n;\ninline void f() { long hook(int); }\n\
             export template <class T> struct R { friend int hook(T); };\n",
        ),
        ("un.cpp", "import n;\nR<int> r;\n"),
        (
            "g.cppm",
            "module;\nint f() { int hook(int); return 1; }\nexport module g;\n\
             export template <class T> struct R { friend long hook(int); };\n",
        ),
        ("ug.cpp", "import g;\nR<int> r;\n"),
    ] {
        std::fs::write(dir.join(file), text).unwrap();
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let run = |args: &[&str]| {
            kiln(&dir, &[&["-std=c++20", compat, "-v", "-fkiln-bmi-image"], args].concat())
        };
        for m in ["m", "e", "n", "g"] {
            let (cppm, pcm) = (format!("{m}.cppm"), format!("{m}.pcm"));
            let (code, _, err) = run(&["--precompile", &cppm, "-o", &pcm]);
            assert_eq!(code, 0, "{err}");
            assert_eq!(err.contains("with a declaration image of "), m == "m", "{err}");
        }
        for file in ["m.pcm", "m.cppm"] {
            let import = format!("-fmodule-file=m={file}");
            let dump = "-fdump-ast=ids,all-files";
            let (code, out, err) = run(&["-fsyntax-only", dump, &import, "um.cpp"]);
            assert_eq!(code, 0, "{err}");
            assert_eq!(
                err.contains("imported 'm' from its declaration image"),
                file == "m.pcm",
                "{err}"
            );
            assert_eq!(function_chains(&out, &["hook"]), ["-", "-", "-"], "{file}\n{out}");
        }
        for file in ["e.pcm", "e.cppm"] {
            let (code, _, err) =
                run(&["-fsyntax-only", &format!("-fmodule-file=e={file}"), "ue.cpp"]);
            assert_eq!(code, 1, "{err}");
            let want = "ue.cpp:2:5: error: declaration of 'hook' in the global module follows \
                        declaration in module e";
            assert!(err.contains(want), "{file}\n{err}");
        }
        // The friend sees the declarations of its template's unit: one of the
        // module (`n`) and one of its global module fragment (`g`).
        for (m, file) in [("n", "n.pcm"), ("n", "n.cppm"), ("g", "g.pcm"), ("g", "g.cppm")] {
            let import = format!("-fmodule-file={m}={file}");
            let (code, _, err) = run(&["-fsyntax-only", &import, &format!("u{m}.cpp")]);
            assert_eq!(code, 1, "{file}\n{err}");
            let want =
                "error: functions that differ only in their return type cannot be overloaded";
            assert!(err.contains(want), "{file}\n{err}");
        }
    }
}

/// WP-5751: the friend in a class template's pattern is linked to the
/// block-scope declaration as well, and checked against it without an
/// instantiation; a qualified definition finds the friend an instantiation
/// declared; a variable template's qualified definition does not take a
/// block-scope variable for its declaration.
#[test]
fn block_declaration_before_template_heads() {
    let dir = scratch("block-before-template-heads");
    let pattern = "struct A {};\nvoid f() { int hook(A); }\n\
                   template <class T> struct R { friend int hook(A); };\n";
    std::fs::write(dir.join("p.cpp"), pattern).unwrap();
    let rejected = [
        (
            "e.cpp",
            "void f() { int h(int); }\n\
             template <class T> struct S { friend int h(int) noexcept; };\n",
            "2:42: error: exception specification in declaration does not match previous declaration",
        ),
        (
            "d.cpp",
            "namespace n { template <class T> struct S { friend int h(int); }; S<int> s; }\n\
             long n::h(int) { return 1; }\n",
            "2:9: error: functions that differ only in their return type cannot be overloaded",
        ),
        (
            "v.cpp",
            "namespace n { void f() { extern int v; } }\ntemplate <class T> int n::v = 1;\n",
            "2:27: error: no member named 'v' in namespace 'n'",
        ),
    ];
    for (file, text, _) in rejected {
        std::fs::write(dir.join(file), text).unwrap();
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let (code, out, err) =
            kiln(&dir, &["-std=c++20", compat, "-fsyntax-only", "-fdump-ast=ids", "p.cpp"]);
        assert_eq!(code, 0, "{err}");
        assert_eq!(function_chains(&out, &["hook"]), ["-", "0"], "{out}");
        for (file, _, want) in rejected {
            let (code, _, err) = kiln(&dir, &["-std=c++20", compat, "-fsyntax-only", file]);
            assert_eq!(code, 1, "{err}");
            assert!(err.contains(&format!("{file}:{want}")), "{err}");
        }
    }
}
