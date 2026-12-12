//! The entity a friend of a templated class's pattern declares (spec/ast.md
//! §4.4 "Friend declarations", WP-5134) through `kiln++`: a PCH snapshot
//! ([cpp.include]) and a module's declaration image ([module.import]) give
//! the same first declarations and `Ast::friend_entity` answers as the
//! declarations parsed in the unit, at `-fclang-compat=19` and `22`.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::friend_form::FriendEntity;
use kiln_ast::types::TypeNames;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::SourceManager;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// Runs `kiln++ args` in `dir`: (exit code, stderr).
fn kiln(dir: &Path, args: &[&str]) -> (i32, String) {
    let (code, _, err) = kiln_out(dir, args);
    (code, err)
}

/// Runs `kiln++ args` in `dir`: (exit code, stdout, stderr).
fn kiln_out(dir: &Path, args: &[&str]) -> (i32, String, String) {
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

/// Friends of templated classes that redeclare an entity, and first
/// declarations, from line 2 of the header and of the module unit.
const BODY: &str = "\
template <class T> class Expected { template <class U> friend class Expected; };
template <class> class Other;
void fn(int);
template <class T> class A { template <class U> friend class Other; friend void fn(int); };
template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); };
template <class U> class Fresh {};
void fresh(int);
template <class T, class V> class P;
template <class T> class P<T, int> { template <class U> friend class Other; friend void fn(int); };
struct M { template <class T> struct In { template <class U> friend class Other; friend void fn(int); }; };
";

/// Forms a module's declaration image does not carry (a friend function
/// template, qualified friends, and a namespace-scope declaration that
/// redeclares a friend a specialization instantiated make the unit fall
/// back), for the PCH.
const PCH_ONLY: &str = "\
template <class U> void ft(U);
template <class T> class B { template <class U> friend void ft(U); };
namespace ns { void f(); class K; template <class> class CT; }
template <class T> class Q { friend void ns::f(); friend class ns::K; template <class U> friend class ns::CT; };
template <class T> class G { template <class U> friend void gfresh(U); };
template <class U> void gfresh(U);
template <class T> class C3 { friend void late(int); template <class U> friend class Late; };
inline C3<int> c3;
void late(int);
template <class U> class Late {};
";

const USE: &str = "Expected<int> e; A<int> a; C<int> c; P<int, int> p; M::In<int> mi;\n";

fn pos(ast: &Ast, sm: &SourceManager, d: DeclId) -> String {
    let lc = sm.line_col(sm.spelling_loc(ast.decls.get(d).loc())).expect("a written location");
    format!("{}:{}", lc.line, lc.col)
}

/// Not an instantiation, nor a member of a specialization.
fn written(ast: &Ast, d: DeclId) -> bool {
    ast.instantiated_from(d).is_none()
        && ast.decls.lexical_ctx(d).is_none_or(|l| {
            ast.decls.get(l).kind() != DeclKind::ClassTemplateSpecialization
                && ast.instantiated_from(l).is_none()
        })
}

/// One line per written function, class (template) or friend declaration
/// outside `use.cpp`: its key (first declaration), or the friend's entity.
fn answers(cl: &[String]) -> Vec<String> {
    answers_of(cl, false)
}

/// [`answers`], of `use.cpp` too when `with_use`.
fn answers_of(cl: &[String], with_use: bool) -> Vec<String> {
    let cl: Vec<String> = cl.to_vec();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        let in_use = |d: DeclId| {
            sm.line_col(sm.spelling_loc(ast.decls.get(d).loc()))
                .is_some_and(|lc| sm.file_name(lc.file).ends_with("use.cpp"))
        };
        let mut out = Vec::new();
        for d in ast.decls.ids().filter(|&d| written(ast, d) && (with_use || !in_use(d))) {
            let n = ast.decls.get(d);
            let mut name = String::new();
            match n.kind() {
                DeclKind::Friend => {
                    let (what, e) = match ast.friend_entity(d) {
                        FriendEntity::Redeclares(e) => ("redeclares", Some(e)),
                        FriendEntity::NewFriendOnly(e) => ("new friend-only", Some(e)),
                        FriendEntity::NamedPerSpecialization(e) => ("per specialization", e),
                        FriendEntity::Type => ("type", None),
                    };
                    let at = e.map(|e| pos(ast, sm, e)).unwrap_or_default();
                    out.push(format!("friend {}: {what} {at}", pos(ast, sm, d)));
                }
                DeclKind::ClassTemplate
                | DeclKind::FunctionTemplate
                | DeclKind::Function
                | DeclKind::CXXRecord
                    if ast.described_template(d).is_none()
                        && !n.has(kiln_ast::decl::DeclFlags::IMPLICIT)
                        && !n.has(kiln_ast::decl::DeclFlags::INJECTED) =>
                {
                    AstNames::new(ast).write_decl_name(d, false, &mut name);
                    let first = pos(ast, sm, ast.first(d));
                    out.push(format!("{name} {}: first {first}", pos(ast, sm, d)));
                }
                _ => {}
            }
        }
        out.sort();
        out
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    r.value.unwrap()
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|&s| s.to_owned()).collect()
}

/// What `BODY` answers from line 2 on, wherever it is parsed: the friends
/// of lines 2, 5, 10 and 11 key the entity they redeclare; those of line 6
/// are first declarations of new entities, which the later namespace-scope
/// declarations (lines 7 and 8) redeclare.
const BODY_ANSWERS: &[&str] = &[
    "A 5:26: first 5:26",
    "C 6:26: first 6:26",
    "Expected 2:26: first 2:26",
    "Expected 2:69: first 2:26",
    "Fresh 6:62: first 6:62",
    "Fresh 7:26: first 6:62",
    "In 11:38: first 11:38",
    "M 11:8: first 11:8",
    "Other 10:70: first 3:24",
    "Other 11:75: first 3:24",
    "Other 3:24: first 3:24",
    "Other 5:62: first 3:24",
    "P 10:26: first 10:26",
    "P 9:35: first 9:35",
    "fn 10:89: first 4:6",
    "fn 11:94: first 4:6",
    "fn 4:6: first 4:6",
    "fn 5:81: first 4:6",
    "fresh 6:81: first 6:81",
    "fresh 8:6: first 6:81",
    "friend 10:64: redeclares 3:24",
    "friend 10:89: redeclares 4:6",
    "friend 11:69: redeclares 3:24",
    "friend 11:94: redeclares 4:6",
    "friend 2:63: redeclares 2:26",
    "friend 5:56: redeclares 3:24",
    "friend 5:81: redeclares 4:6",
    "friend 6:56: new friend-only 6:62",
    "friend 6:81: new friend-only 6:81",
];

/// What `PCH_ONLY` adds, from line 12 on: the friends of lines 16 and 18
/// are first declarations; the later namespace-scope declarations of line
/// 18's redeclare them, also after `C3<int>` instantiated its friends (line
/// 19), while a function template (line 17) keeps its own.
const PCH_ONLY_ANSWERS: &[&str] = &[
    "B 13:26: first 13:26",
    "C3 18:26: first 18:26",
    "G 16:26: first 16:26",
    "Late 18:86: first 18:86",
    "Late 21:26: first 18:86",
    "CT 14:58: first 14:58",
    "K 14:32: first 14:32",
    "Q 15:26: first 15:26",
    "f 14:21: first 14:21",
    "f 15:46: first 14:21",
    "friend 13:61: redeclares 12:25",
    "friend 15:46: redeclares 14:21",
    "friend 15:58: type ",
    "friend 15:97: redeclares 14:58",
    "friend 16:61: new friend-only 16:61",
    "friend 18:43: new friend-only 18:43",
    "friend 18:80: new friend-only 18:86",
    "ft 12:25: first 12:25",
    "ft 13:61: first 12:25",
    "gfresh 16:61: first 16:61",
    "gfresh 17:25: first 17:25",
    "late 18:43: first 18:43",
    "late 20:6: first 18:43",
];

fn sorted(lists: &[&[&str]]) -> Vec<String> {
    let mut v: Vec<String> = lists.concat().iter().map(|&s| s.to_owned()).collect();
    v.sort();
    v
}

#[test]
fn pattern_friend_entities_survive_a_snapshot() {
    let dir = scratch("pattern-friend-pch");
    std::fs::write(dir.join("p.h"), format!("#pragma once\n{BODY}{PCH_ONLY}")).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("{USE}Q<int> q; B<int> b; G<int> g;\n")).unwrap();
    let (header, user) = (dir.join("p.h"), dir.join("use.cpp"));
    let (header, user) = (header.to_str().unwrap(), user.to_str().unwrap());
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let direct =
            answers(&args(&["-fsyntax-only", "-std=c++20", compat, "-include", header, user]));
        assert_eq!(direct, sorted(&[BODY_ANSWERS, PCH_ONLY_ANSWERS]), "{compat}");
        // The library entry restores no snapshot: compare the AST dump of
        // every file, whose `prev=` links `Ast::prev` computes, and the
        // friend bindings `Ast::friend_entity` reads.
        let (code, err) =
            kiln(&dir, &["-std=c++20", compat, "-x", "c++-header", "p.h", "-o", "p.pch"]);
        assert_eq!(code, 0, "{err}");
        let dump = |prefix: &[&str]| {
            let flags = ["-std=c++20", compat, "-fsyntax-only", "-fkiln-dump-friend-bindings"];
            let ast = ["-fdump-ast=ids,all-files"];
            let (code, out, err) =
                kiln_out(&dir, &[&flags[..], &ast, prefix, &["use.cpp"]].concat());
            assert_eq!(code, 0, "{err}");
            (out, err)
        };
        let (included, _) = dump(&["-include", "p.h"]);
        let (restored, err) = dump(&["-include-pch", "p.pch"]);
        assert!(err.contains("snapshot-timing: restore"), "{err}");
        assert_eq!(restored, included, "{compat}");
        // The pattern friends of `A` (line 5) name their entities' latest
        // declarations then; the first declaration friend of `C` none.
        let line = |needle: &str| {
            included
                .lines()
                .find(|l| l.contains(needle) && !l.contains(" friend "))
                .unwrap_or_else(|| panic!("no {needle:?} in {included}"))
                .to_owned()
        };
        assert!(line("friend_undeclared fn 'void (int)'").contains(" prev=#d"), "{included}");
        assert!(!line("friend_undeclared fresh 'void (int)'").contains(" prev="), "{included}");
    }
}

#[test]
fn pattern_friend_entities_survive_a_module_image() {
    let dir = scratch("pattern-friend-image");
    std::fs::write(dir.join("pf.cppm"), format!("export module pf; export {{\n{BODY}}}\n"))
        .unwrap();
    std::fs::write(dir.join("p.h"), format!("#pragma once\n{BODY}")).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("import pf;\n{USE}")).unwrap();
    let (header, user) = (dir.join("p.h"), dir.join("use.cpp"));
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let common = ["-std=c++20", compat, "-v", "-fkiln-bmi-image"];
        let (code, err) =
            kiln(&dir, &[&common[..], &["--precompile", "pf.cppm", "-o", "pf.pcm"]].concat());
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("with a declaration image of "), "{err}");
        let (code, err) = kiln(
            &dir,
            &[&common[..], &["-fsyntax-only", "-fmodule-file=pf=pf.pcm", "use.cpp"]].concat(),
        );
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("imported 'pf' from its declaration image"), "{err}");
        let pcm = dir.join("pf.pcm");
        let imported = answers(&args(&[
            "-fsyntax-only",
            "-std=c++20",
            compat,
            "-fkiln-bmi-image",
            &format!("-fmodule-file=pf={}", pcm.to_str().unwrap()),
            user.to_str().unwrap(),
        ]));
        assert_eq!(imported, sorted(&[BODY_ANSWERS]), "{compat}");
        // The same lines as the declarations parsed in one unit.
        std::fs::write(&user, USE).unwrap();
        let direct = answers(&args(&[
            "-fsyntax-only",
            "-std=c++20",
            compat,
            "-include",
            header.to_str().unwrap(),
            user.to_str().unwrap(),
        ]));
        std::fs::write(&user, format!("import pf;\n{USE}")).unwrap();
        assert_eq!(imported, direct, "{compat}");
    }
}

/// The first-declaration friends of a module interface's class template,
/// from line 2 of the interface and of the header.
const IFACE: &str = "\
template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); };
";

/// The later declarations, in the unit that imports the interface, from
/// line 2.
const IMPL: &str = "\
template <class U> class Fresh {};
void fresh(int);
Fresh<int>* p; void g() { fresh(1); }
";

/// A module implementation unit's namespace-scope declarations join the
/// groups of the first-declaration friends its interface declared, as in
/// one unit, whether the interface is replayed (kind 1) or imported from
/// its declaration image (kind 2).
#[test]
fn importing_units_join_first_declaration_friends() {
    let dir = scratch("pattern-friend-impl");
    std::fs::write(dir.join("pf.cppm"), format!("export module pf; export {{\n{IFACE}}}\n"))
        .unwrap();
    std::fs::write(dir.join("p.h"), format!("#pragma once\n{IFACE}")).unwrap();
    std::fs::write(dir.join("impl.cpp"), format!("module pf;\n{IMPL}")).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("\n{IMPL}")).unwrap();
    let path = |f: &str| dir.join(f).to_str().unwrap().to_owned();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let direct = answers_of(
            &args(&[
                "-fsyntax-only",
                "-std=c++20",
                compat,
                "-include",
                &path("p.h"),
                &path("use.cpp"),
            ]),
            true,
        );
        for (kind, image) in [("-fkiln-bmi-kind=1", false), ("-fkiln-bmi-kind=2", true)] {
            let mut common = vec!["-std=c++20", compat, "-v", kind];
            if image {
                common.push("-fkiln-bmi-image");
            }
            let (code, err) =
                kiln(&dir, &[&common[..], &["--precompile", "pf.cppm", "-o", "pf.pcm"]].concat());
            assert_eq!(code, 0, "{err}");
            assert_eq!(err.contains("with a declaration image of "), image, "{err}");
            let module = format!("-fmodule-file=pf={}", path("pf.pcm"));
            let (code, err) =
                kiln(&dir, &[&common[..], &["-fsyntax-only", &module, "impl.cpp"]].concat());
            assert_eq!(code, 0, "{err}");
            assert_eq!(err.contains("from its declaration image"), image, "{err}");
            let mut cl = vec!["-fsyntax-only", "-std=c++20", compat, kind, &module];
            if image {
                cl.push("-fkiln-bmi-image");
            }
            let imported = answers_of(&args(&[&cl[..], &[&path("impl.cpp")]].concat()), true);
            assert_eq!(imported, direct, "{compat} {kind}");
        }
        for key in ["Fresh 2:26: first 2:62", "fresh 3:6: first 2:81"] {
            assert!(direct.iter().any(|l| l == key), "{compat}: {key} not in {direct:?}");
        }
    }
}
