//! The entity a friend of a templated class's pattern declares (spec/ast.md
//! §4.4 "Friend declarations", WP-5134) through `kiln++`: a PCH snapshot
//! ([cpp.include]) and a module's declaration image ([module.import]) give
//! the same entity keys (`Ast::entity_key`) and `Ast::friend_entity`
//! answers as the declarations parsed in the unit, at `-fclang-compat=19`
//! and `22`. Every unit compiled in-process, imported declarations
//! included, also keeps the redeclaration chains outside the patterns free
//! of pattern friends (`assert_chains_untouched`); a restored PCH snapshot
//! is compared with `-include` through the AST dump, whose `prev=` links
//! `Ast::prev` computes.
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
        assert_chains_untouched(ast, &format!("{cl:?}"));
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
                    let first = pos(ast, sm, ast.entity_key(d));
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

/// The invariant of spec/ast.md §4.4 ("Invariant"): a friend of a templated
/// class's pattern that keys an entity is alone in its redeclaration group,
/// and a friend linked off a chain is never visited from it; following
/// `prev` from any other declaration ends at its `first`.
fn assert_chains_untouched(ast: &Ast, ctx: &str) {
    let keying = |x: DeclId| ast.pattern_friend_declared(x).is_some();
    let special = |x: DeclId| ast.is_pattern_friend_link(x) || keying(x);
    for d in ast.decls.ids() {
        if keying(d) {
            let p = ast.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
            assert_eq!(ast.redecls_of(p).collect::<Vec<_>>(), [p], "{ctx}: keying friend {d:?}");
            assert_eq!(ast.first(d), d, "{ctx}: keying friend {d:?}");
            continue;
        }
        if special(d) {
            continue;
        }
        let first = ast.first(d);
        let reached = [Some(first), ast.prev(d), Some(ast.latest(d)), ast.definition(d)];
        for x in reached.into_iter().flatten().chain(ast.redecls_of(d)) {
            assert!(!special(x), "{ctx}: {d:?} reaches pattern friend {x:?}");
        }
        let mut at = d;
        let mut steps = 0;
        while let Some(p) = ast.prev(at) {
            at = p;
            steps += 1;
            assert!(steps <= 4096, "{ctx}: a cyclic `prev` chain from {d:?}");
        }
        assert_eq!(at, first, "{ctx}: `prev` from {d:?} ends at {at:?}, not at `first`");
    }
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

/// A module implementation unit's namespace-scope declarations are keyed by
/// the first-declaration friends its interface declared, as in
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

/// `FR` declares both forms in a class, `LT` both forms outside one.
fn shape(src: &str) -> String {
    src.replace("FR", "template <class U> friend class Fresh; friend void fresh(int);")
        .replace("LT", "template <class U> class Fresh {}; void fresh(int);")
}

/// The number of keys (distinct first declarations) of the class template
/// `Fresh` and of the function `fresh` among the written declarations the
/// unit `cl` compiles sees, imported ones included.
fn fresh_keys(cl: &[String]) -> (usize, usize) {
    let r = run_front_end("kiln++", cl, FrontEndOptions::default(), |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        assert_chains_untouched(ast, &format!("{cl:?}"));
        let at = |d: DeclId| {
            let lc = sm.line_col(sm.spelling_loc(ast.decls.get(d).loc())).expect("a location");
            format!("{}:{}:{}", sm.file_name(lc.file), lc.line, lc.col)
        };
        let (mut classes, mut fns) = (Vec::new(), Vec::new());
        for d in ast.decls.ids().filter(|&d| written(ast, d)) {
            let n = ast.decls.get(d);
            let into = match n.kind() {
                DeclKind::ClassTemplate => &mut classes,
                DeclKind::Function if ast.described_template(d).is_none() => &mut fns,
                _ => continue,
            };
            let mut name = String::new();
            AstNames::new(ast).write_decl_name(d, false, &mut name);
            if name.rsplit("::").next()
                == Some(if n.kind() == DeclKind::Function { "fresh" } else { "Fresh" })
            {
                into.push(at(ast.entity_key(d)));
            }
        }
        for v in [&mut classes, &mut fns] {
            v.sort();
            v.dedup();
        }
        (classes.len(), fns.len())
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{cl:?}: {:?}", r.first_error);
    r.value.unwrap()
}

/// A module shape: its name, the units (written in order; `impl.cpp` is
/// the unit checked, the others are module units precompiled in order),
/// the keys of `Fresh` and `fresh` in `impl.cpp`, and whether `impl.cpp`
/// imports declaration images under `-fkiln-bmi-image`.
type ModuleShape = (&'static str, &'static [(&'static str, &'static str)], usize, usize, bool);

const IFACE_C: &str =
    "export module pf; export namespace n { template <class T> class C { FR }; }\n";
const IMPL_LT: &str = "module pf;\nnamespace n { LT }\nn::Fresh<int>* p;\n";

/// spec/ast.md §4.4: a declaration that the importing unit attaches to the
/// friend's module is keyed by the friend, whatever namespace block,
/// partition or other friend it is in; one attached to the global module
/// or another module (a non-module importer, `extern "C++"` in a module
/// unit, another module) is another entity.
const MODULE_SHAPES: &[ModuleShape] = &[
    ("M1", &[("pf.cppm", IFACE_C), ("impl.cpp", IMPL_LT)], 1, 1, true),
    (
        "M2",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { int a; }\nexport namespace n { template <class T> class C { FR }; }\n",
            ),
            ("impl.cpp", IMPL_LT),
        ],
        1,
        1,
        true,
    ),
    (
        "M3",
        &[
            ("pf.cppm", "export module pf; export { template <class T> class C { FR }; }\n"),
            ("impl.cpp", "module pf;\nLT\nFresh<int>* p;\n"),
        ],
        1,
        1,
        true,
    ),
    (
        "M4",
        &[
            ("pf.cppm", IFACE_C),
            (
                "impl.cpp",
                "module;\nnamespace n { int gmf; }\nmodule pf;\nnamespace n { LT }\nn::Fresh<int>* p;\n",
            ),
        ],
        1,
        1,
        false,
    ),
    (
        "M5",
        &[
            (
                "part.cppm",
                "export module pf:part; export namespace n { template <class T> class C { FR }; }\n",
            ),
            ("pf.cppm", "export module pf;\nexport import :part;\nnamespace n { LT }\n"),
            ("impl.cpp", "import pf;\nn::C<int> c;\n"),
        ],
        1,
        1,
        false,
    ),
    (
        "M6",
        &[
            ("pf.cppm", IFACE_C),
            ("impl.cpp", "import pf;\nnamespace n { LT }\nn::Fresh<int>* p;\n"),
        ],
        2,
        2,
        true,
    ),
    (
        "M7",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C1 { FR }; }\nexport namespace n { template <class T> class C2 { FR }; }\n",
            ),
            ("impl.cpp", IMPL_LT),
        ],
        1,
        1,
        true,
    ),
    (
        "M8",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C { FR }; }\nnamespace n { LT }\n",
            ),
            ("impl.cpp", "import pf;\nn::C<int> c;\n"),
        ],
        1,
        1,
        true,
    ),
    (
        "M9",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C1 { FR }; }\nexport namespace n { template <class T> class C2 { FR }; }\n",
            ),
            ("impl.cpp", "import pf;\nn::C1<int> c;\n"),
        ],
        1,
        1,
        true,
    ),
    (
        "M10",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C1 { FR }; }\n",
            ),
            (
                "impl.cpp",
                "module pf;\nnamespace n { template <class T> class C2 { FR }; }\nnamespace n { LT }\nn::Fresh<int>* p;\n",
            ),
        ],
        1,
        1,
        true,
    ),
    (
        "M11",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C1 { FR }; }\n",
            ),
            (
                "impl.cpp",
                "module pf;\nnamespace n { struct D { FR }; }\nnamespace n { LT }\nn::Fresh<int>* p;\n",
            ),
        ],
        1,
        1,
        true,
    ),
    (
        "M12",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { inline namespace v1 { template <class T> class C { FR }; } }\n",
            ),
            (
                "impl.cpp",
                "module pf;\nnamespace n { inline namespace v1 { LT } }\nn::Fresh<int>* p;\n",
            ),
        ],
        1,
        1,
        true,
    ),
    (
        "M13",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C { FR };\ninline C<int> ci; }\n",
            ),
            ("impl.cpp", IMPL_LT),
        ],
        1,
        1,
        true,
    ),
    (
        "M14",
        &[
            (
                "pf.cppm",
                "export module pf; extern \"C++\" { export namespace n { template <class T> class C { FR }; } }\n",
            ),
            ("impl.cpp", "import pf;\nnamespace n { LT }\nn::Fresh<int>* p;\n"),
        ],
        1,
        1,
        true,
    ),
    (
        "M15",
        &[
            ("pf.cppm", IFACE_C),
            ("impl.cpp", "module pf;\nextern \"C++\" { namespace n { LT } }\nn::Fresh<int>* p;\n"),
        ],
        2,
        2,
        true,
    ),
    (
        "M16",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C { FR }; }\nexport namespace n { LT }\n",
            ),
            ("impl.cpp", "import pf;\nn::Fresh<int>* p;\n"),
        ],
        1,
        1,
        true,
    ),
    (
        "M17",
        &[
            ("pf.cppm", IFACE_C),
            ("impl.cpp", "export module q;\nimport pf;\nnamespace n { LT }\nn::Fresh<int>* p;\n"),
        ],
        2,
        2,
        true,
    ),
    (
        "M18",
        &[
            ("pf.cppm", "export module pf; export { template <class T> class C { FR }; }\n"),
            ("impl.cpp", "import pf;\nLT\nFresh<int>* p;\n"),
        ],
        2,
        2,
        true,
    ),
    (
        "M19",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C1 { FR }; }\n",
            ),
            ("impl.cpp", "import pf;\nnamespace n { template <class T> class C2 { FR }; }\n"),
        ],
        2,
        2,
        true,
    ),
    (
        "M20",
        &[
            (
                "pf.cppm",
                "export module pf; export namespace n { template <class T> class C1 { FR }; }\nexport namespace n { struct D { FR }; }\n",
            ),
            ("impl.cpp", IMPL_LT),
        ],
        1,
        1,
        true,
    ),
    // The namespace first declared by another module the interface imports.
    (
        "namespace from another module",
        &[
            ("other.cppm", "export module other;\nexport namespace n { int o; }\n"),
            (
                "pf.cppm",
                "export module pf;\nimport other;\nexport namespace n { template <class T> class C { FR }; }\n",
            ),
            ("impl.cpp", "module pf;\nimport other;\nnamespace n { LT }\nn::Fresh<int>* p;\n"),
        ],
        1,
        1,
        true,
    ),
];

/// The module name of a module unit `file` (`pf:part` for a partition).
fn module_name(src: &str) -> &str {
    let decl = src.lines().find_map(|l| l.strip_prefix("export module ")).unwrap();
    decl.split(';').next().unwrap()
}

/// Precompiles the module units of `units` in `dir` with `flags`, in order:
/// the `-fmodule-file=` arguments that import them.
fn precompile(dir: &Path, units: &[(&str, &str)], flags: &[&str], case: &str) -> Vec<String> {
    let mut mods: Vec<String> = Vec::new();
    for &(file, src) in
        units.iter().filter(|(f, _)| Path::new(f).extension().is_some_and(|e| e == "cppm"))
    {
        let pcm = file.replace(".cppm", ".pcm");
        let mods_ref: Vec<&str> = mods.iter().map(String::as_str).collect();
        let (code, err) =
            kiln(dir, &[flags, &mods_ref, &["--precompile", file, "-o", &pcm]].concat());
        assert_eq!(code, 0, "{case}: {file}: {err}");
        let pcm = dir.join(pcm);
        mods.push(format!("-fmodule-file={}={}", module_name(src), pcm.to_str().unwrap()));
    }
    mods
}

/// Each module shape, the interface replayed (kind 1) or imported from its
/// declaration image (kind 2), at both compatibility levels.
#[test]
fn module_units_join_first_declaration_friends_of_their_module() {
    for &(case, units, classes, fns, image_used) in MODULE_SHAPES {
        let dir = scratch(&format!("pattern-friend-module-{}", case.replace(' ', "-")));
        for &(file, src) in units {
            std::fs::write(dir.join(file), shape(src)).unwrap();
        }
        let user = dir.join("impl.cpp");
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for (kind, image) in [("-fkiln-bmi-kind=1", false), ("-fkiln-bmi-kind=2", true)] {
                let ctx = format!("{case} {compat} {kind}");
                let mut flags = vec!["-std=c++20", compat, kind];
                if image {
                    flags.push("-fkiln-bmi-image");
                }
                let mods = precompile(&dir, units, &flags, &ctx);
                let mods: Vec<&str> = mods.iter().map(String::as_str).collect();
                let (code, err) = kiln(
                    &dir,
                    &[&flags[..], &["-v", "-fsyntax-only"], &mods, &["impl.cpp"]].concat(),
                );
                assert_eq!(code, 0, "{ctx}: {err}");
                assert_eq!(
                    err.contains("from its declaration image"),
                    image && image_used,
                    "{ctx}: {err}"
                );
                let cl =
                    [&flags[..], &["-fsyntax-only"], &mods, &[user.to_str().unwrap()]].concat();
                assert_eq!(fresh_keys(&args(&cl)), (classes, fns), "{ctx}");
            }
        }
    }
}

/// M1 and M15 with `n::C<int>` instantiated in the implementation unit:
/// M1's friends redeclare the entity the unit declared; M15's would
/// redeclare one the unit attached to the global module, which is
/// ill-formed ([module.unit]/7, [basic.link]/11).
#[test]
fn instantiating_after_a_module_unit_declaration() {
    let dir = scratch("pattern-friend-module-inst");
    std::fs::write(dir.join("pf.cppm"), shape(IFACE_C)).unwrap();
    let m1 = "module pf;\nnamespace n { LT }\nn::Fresh<int>* p; void g() { n::fresh(1); }\nn::C<int> ci;\n";
    let m15 =
        "module pf;\nextern \"C++\" { namespace n { LT } }\nn::Fresh<int>* p;\nn::C<int> ci;\n";
    std::fs::write(dir.join("m1.cpp"), shape(m1)).unwrap();
    std::fs::write(dir.join("m15.cpp"), shape(m15)).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (kind, image) in [("-fkiln-bmi-kind=1", false), ("-fkiln-bmi-kind=2", true)] {
            let mut flags = vec!["-std=c++20", compat, kind];
            if image {
                flags.push("-fkiln-bmi-image");
            }
            let mods = precompile(&dir, &[("pf.cppm", IFACE_C)], &flags, "inst");
            let unit =
                |f: &str| kiln(&dir, &[&flags[..], &["-fsyntax-only", &mods[0], f]].concat());
            let (code, err) = unit("m1.cpp");
            assert_eq!(code, 0, "{compat} {kind}: {err}");
            let (code, err) = unit("m15.cpp");
            assert_ne!(code, 0, "{compat} {kind}");
            assert!(
                err.contains("error: declaration of 'Fresh' in module pf follows declaration in the global module"),
                "{compat} {kind}: {err}"
            );
        }
    }
}

/// The PCH shapes: the header's friends, the unit's later declarations;
/// one key, and a restored snapshot and a replayed PCH give the dumps
/// (AST ids, friend bindings, written references) of `-include`.
#[test]
fn pch_prefixes_join_first_declaration_friends() {
    let cases: &[(&str, &str, &str)] = &[
        (
            "P1",
            "namespace n { template <class T> class C { FR }; }\n",
            "namespace n { LT }\nn::Fresh<int>* p; void g() { n::fresh(1); }\n",
        ),
        (
            "P2",
            "namespace n { int a; }\nnamespace n { template <class T> class C { FR }; }\n",
            "namespace n { int b; }\nnamespace n { LT }\nn::Fresh<int>* p;\n",
        ),
        (
            "P3",
            "namespace n { template <class T> class C1 { FR }; }\n",
            "namespace n { template <class T> class C2 { FR }; }\nnamespace n { LT }\nn::Fresh<int>* p;\n",
        ),
        (
            "P4",
            "namespace n { template <class T> class C { FR };\ninline C<int> ci; }\n",
            "namespace n { LT }\nn::Fresh<int>* p;\n",
        ),
        (
            "P5",
            "namespace n { template <class T> class C1 { FR }; }\nnamespace n { template <class T> class C2 { FR }; }\n",
            "n::C1<int> c;\n",
        ),
        (
            "P6",
            "namespace n { template <class T> class C1 { FR }; }\n",
            "namespace n { struct D { FR }; }\nnamespace n { LT }\nn::Fresh<int>* p;\n",
        ),
    ];
    for &(case, header, user) in cases {
        let dir = scratch(&format!("pattern-friend-pch-{case}"));
        std::fs::write(dir.join("p.h"), format!("#pragma once\n{}", shape(header))).unwrap();
        std::fs::write(dir.join("use.cpp"), shape(user)).unwrap();
        let (h, u) = (dir.join("p.h"), dir.join("use.cpp"));
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let ctx = format!("{case} {compat}");
            let std = ["-std=c++20", compat, "-fkiln-written-refs"];
            let cl = [
                "-std=c++20",
                compat,
                "-fsyntax-only",
                "-include",
                h.to_str().unwrap(),
                u.to_str().unwrap(),
            ];
            assert_eq!(fresh_keys(&args(&cl)), (1, 1), "{ctx}");
            let (code, err) =
                kiln(&dir, &[&std[..], &["-x", "c++-header", "p.h", "-o", "p.pch"]].concat());
            assert_eq!(code, 0, "{ctx}: {err}");
            let (code, err) = kiln(
                &dir,
                &[&std[..], &["-fno-kiln-pch-snapshot", "-x", "c++-header", "p.h", "-o", "pr.pch"]]
                    .concat(),
            );
            assert_eq!(code, 0, "{ctx}: {err}");
            for dump in [
                &["-fkiln-dump-friend-bindings", "-fdump-ast=ids,all-files"][..],
                &["-fkiln-dump-written-refs"],
            ] {
                let run = |prefix: &[&str]| {
                    let (code, out, err) = kiln_out(
                        &dir,
                        &[&std[..], &["-fsyntax-only"], dump, prefix, &["use.cpp"]].concat(),
                    );
                    assert_eq!(code, 0, "{ctx}: {err}");
                    (out, err)
                };
                let (included, _) = run(&["-include", "p.h"]);
                let (restored, err) = run(&["-include-pch", "p.pch"]);
                assert!(err.contains("snapshot-timing: restore"), "{ctx}: {err}");
                let (replayed, err) = run(&["-include-pch", "pr.pch"]);
                assert!(!err.contains("snapshot-timing: restore"), "{ctx}: {err}");
                assert_eq!(restored, included, "{ctx}: snapshot {dump:?}");
                assert_eq!(replayed, included, "{ctx}: replay {dump:?}");
            }
        }
    }
}

/// Header units: their declarations are attached to the global module, so
/// a later declaration in the importing unit (a non-module unit or a
/// module unit) is keyed by a header unit's friend, imported in-process
/// (`import "p.h"`) or from a module file of kind 1 or 2.
#[test]
fn header_unit_friends_join_like_global_module_declarations() {
    let cases: &[(&str, &str, &str, usize)] = &[
        (
            "HU1",
            "namespace n { template <class T> class C { FR }; }\n",
            "import \"p.h\";\nnamespace n { LT }\nn::Fresh<int>* p; void g() { n::fresh(1); }\n",
            1,
        ),
        (
            "HU2",
            "namespace n { template <class T> class C { FR }; }\n",
            "export module q;\nimport \"p.h\";\nnamespace n { LT }\nn::Fresh<int>* p;\n",
            2,
        ),
        (
            "HU3",
            "namespace n { template <class T> class C1 { FR }; }\nnamespace n { template <class T> class C2 { FR }; }\n",
            "import \"p.h\";\nn::C2<int> c2;\n",
            1,
        ),
        (
            "HU4",
            "namespace n { template <class T> class C { FR }; }\nnamespace n { LT }\n",
            "import \"p.h\";\nn::C<int> c; n::Fresh<int>* p;\n",
            1,
        ),
        (
            "HU5",
            "namespace n { template <class T> class C { FR }; }\n",
            "import \"p.h\";\nnamespace n { struct D { FR }; }\nnamespace n { LT }\nn::Fresh<int>* p;\n",
            1,
        ),
    ];
    for &(case, header, user, n) in cases {
        let dir = scratch(&format!("pattern-friend-hu-{case}"));
        std::fs::write(dir.join("p.h"), format!("#pragma once\n{}", shape(header))).unwrap();
        std::fs::write(dir.join("use.cpp"), shape(user)).unwrap();
        let u = dir.join("use.cpp");
        let u = u.to_str().unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let ctx = format!("{case} {compat}");
            let cl = ["-std=c++20", compat, "-fsyntax-only", u];
            assert_eq!(fresh_keys(&args(&cl)), (n, n), "{ctx} in-process");
            for (kind, image) in [("-fkiln-bmi-kind=1", false), ("-fkiln-bmi-kind=2", true)] {
                let mut flags = vec!["-std=c++20", compat, kind];
                if image {
                    flags.push("-fkiln-bmi-image");
                }
                let hu = ["-fmodule-header=user", "-x", "c++-user-header", "p.h", "-o", "hu.pcm"];
                let (code, err) = kiln(&dir, &[&flags[..], &hu].concat());
                assert_eq!(code, 0, "{ctx} {kind}: {err}");
                let m = dir.join("hu.pcm");
                let m = format!("-fmodule-file={}", m.to_str().unwrap());
                let cl = [&flags[..], &["-fsyntax-only", &m, u]].concat();
                assert_eq!(fresh_keys(&args(&cl)), (n, n), "{ctx} {kind}");
            }
        }
    }
}

/// The private module fragment is part of the module's interface unit
/// ([module.private.frag]): its later declarations and friends are keyed by
/// the interface's friends, and an importer sees one entity.
#[test]
fn private_module_fragment_declarations_join_first_declaration_friends() {
    let iface = "export module pf;\nexport namespace n { template <class T> class C1 { FR }; }\nmodule :private;\n";
    let dir = scratch("pattern-friend-pmf");
    for (file, tail) in [
        ("later.cppm", "namespace n { LT }\nn::Fresh<int>* p; void g() { n::fresh(1); }\n"),
        ("friend.cppm", "namespace n { template <class T> class C2 { FR }; }\nn::C2<int> c2;\n"),
    ] {
        std::fs::write(dir.join(file), shape(&format!("{iface}{tail}"))).unwrap();
    }
    std::fs::write(dir.join("use.cpp"), "import pf;\nn::C1<int> c;\n").unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for file in ["later.cppm", "friend.cppm"] {
            let f = dir.join(file);
            let cl = ["-std=c++20", compat, "-fsyntax-only", f.to_str().unwrap()];
            assert_eq!(fresh_keys(&args(&cl)), (1, 1), "{compat} {file}");
        }
        for (kind, image) in [("-fkiln-bmi-kind=1", false), ("-fkiln-bmi-kind=2", true)] {
            let mut flags = vec!["-std=c++20", compat, kind];
            if image {
                flags.push("-fkiln-bmi-image");
            }
            let (code, err) =
                kiln(&dir, &[&flags[..], &["--precompile", "later.cppm", "-o", "pf.pcm"]].concat());
            assert_eq!(code, 0, "{compat} {kind}: {err}");
            let (m, u) = (dir.join("pf.pcm"), dir.join("use.cpp"));
            let m = format!("-fmodule-file=pf={}", m.to_str().unwrap());
            let cl = [&flags[..], &["-fsyntax-only", &m, u.to_str().unwrap()]].concat();
            assert_eq!(fresh_keys(&args(&cl)), (1, 1), "{compat} {kind}");
        }
    }
}

fn check_qualified_pattern_friends(cl: &[String], label: &str) {
    let r = run_front_end("kiln++", cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        assert_chains_untouched(ast, label);
        let first_f = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && written(ast, d)
                    && !ast.is_pattern_friend_link(d)
                    && {
                        let mut s = String::new();
                        AstNames::new(ast).write_decl_name(d, true, &mut s);
                        s == "n::f"
                    }
            })
            .expect("namespace n::f");
        let pat_friends: Vec<_> = ast
            .decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend && written(ast, d))
            .collect();
        assert_eq!(pat_friends.len(), 3, "{label}: 3 pattern friends");
        for fd in pat_friends {
            let kiln_ast::decl::FriendTarget::Decl(t) = ast.decls.friend_target(fd) else {
                panic!("{label}: expected FriendTarget::Decl");
            };
            assert_eq!(ast.first(t), first_f, "{label}: first");
            assert_eq!(ast.entity_key(t), first_f, "{label}: entity_key");
            assert!(ast.is_pattern_friend_link(t), "{label}: is_pattern_friend_link");
            assert_eq!(
                ast.friend_entity(fd),
                FriendEntity::Redeclares(first_f),
                "{label}: friend_entity"
            );
        }
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{label}: {:?}", r.first_error);
}

/// `[temp.friend]/1`, `[dcl.meaning]/1` (WP-5193): qualified pattern friend
/// function templates (`n::f(U)`, `::n::f(U)`) carry their off-chain link
/// (`first`, `entity_key`, `is_pattern_friend_link`, `FriendEntity::Redeclares`)
/// identically through a PCH snapshot and a module BMI.
#[test]
fn qualified_pattern_friend_template_carries_across_pch_and_module() {
    let body = "\
namespace n {
  template <class T> int f(T);
  template <class T> struct S {
    template <class U> friend int f(U);
    template <class U> friend int n::f(U);
    template <class U> friend int ::n::f(U);
  };
}
";
    let dir = scratch("pattern-friend-qual-carry");
    std::fs::write(dir.join("h.h"), format!("#pragma once\n{body}")).unwrap();
    std::fs::write(dir.join("use.cpp"), "n::S<int> s;\n").unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module qpf;\nexport {body}")).unwrap();
    std::fs::write(dir.join("use_m.cpp"), "import qpf;\nn::S<int> s;\n").unwrap();
    let h = dir.join("h.h");
    let use_cpp = dir.join("use.cpp");
    let use_m = dir.join("use_m.cpp");
    let pcm = dir.join("qpf.pcm");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        check_qualified_pattern_friends(
            &args(&[
                "-std=c++20",
                compat,
                "-fsyntax-only",
                "-include",
                h.to_str().unwrap(),
                use_cpp.to_str().unwrap(),
            ]),
            &format!("direct {compat}"),
        );
        let (code, err) =
            kiln(&dir, &["-std=c++20", compat, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(code, 0, "pch build {compat}: {err}");
        let dump = |prefix: &[&str]| {
            let flags = [
                "-std=c++20",
                compat,
                "-fsyntax-only",
                "-fkiln-dump-friend-bindings",
                "-fdump-ast=ids,all-files",
            ];
            let (code, out, err) = kiln_out(&dir, &[&flags[..], prefix, &["use.cpp"]].concat());
            assert_eq!(code, 0, "pch dump {compat} {prefix:?}: {err}");
            (out, err)
        };
        let (included, _) = dump(&["-include", "h.h"]);
        let (restored, err) = dump(&["-include-pch", "h.pch"]);
        assert!(err.contains("snapshot-timing: restore"), "pch restore {compat}: {err}");
        assert_eq!(restored, included, "pch diff {compat}");
        for (kind, image) in [("-fkiln-bmi-kind=1", false), ("-fkiln-bmi-kind=2", true)] {
            let mut flags = vec!["-std=c++20", compat, kind];
            if image {
                flags.push("-fkiln-bmi-image");
            }
            let (code, err) =
                kiln(&dir, &[&flags[..], &["--precompile", "m.cppm", "-o", "qpf.pcm"]].concat());
            assert_eq!(code, 0, "bmi build {compat} {kind}: {err}");
            let mflag = format!("-fmodule-file=qpf={}", pcm.to_str().unwrap());
            check_qualified_pattern_friends(
                &args(&[&flags[..], &["-fsyntax-only", &mflag, use_m.to_str().unwrap()]].concat()),
                &format!("bmi {compat} {kind}"),
            );
        }
    }
}
