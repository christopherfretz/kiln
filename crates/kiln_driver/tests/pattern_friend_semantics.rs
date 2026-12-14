//! A friend of a templated class's pattern that declared an entity first
//! only keys it (spec/ast.md §4.4 "The entity key", "Invariant"; WP-5134):
//! every property of the later declaration outside the patterns is read
//! from its own redeclaration chain, exactly as without the friend. Its
//! storage class and language linkage (the symbol it is emitted and called
//! under, also through a PCH snapshot and replay, a module interface of
//! kind 1 and 2, and a two-unit link), its module export (an importer may
//! not name a non-exported later declaration), the first-declaration rule
//! of [dcl.contract.func], the C-language-linkage conflict table and
//! `-Wundefined-internal` give what clang 19 and 22 give, at
//! `-fclang-compat=19` and `22`, while `Ast::entity_key` still answers one
//! key.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::friend_form::FriendEntity;
use kiln_ast::types::TypeNames;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

/// The module-file kinds: replayed (kind 1) and imported from the
/// declaration image (kind 2).
const KINDS: [&[&str]; 2] = [&["-fkiln-bmi-kind=1"], &["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]];

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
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

/// The `-S -emit-llvm -O0` module of `args`, which must compile.
fn ir(dir: &Path, args: &[&str]) -> String {
    let (code, out, err) = kiln_out(dir, &[args, &["-S", "-emit-llvm", "-O0", "-o", "-"]].concat());
    assert_eq!(code, 0, "{args:?}: {err}");
    out
}

/// The `define` lines of `ir` and its call instructions, trimmed, sorted.
fn symbols(ir: &str) -> Vec<String> {
    let mut v: Vec<String> = ir
        .lines()
        .filter(|l| l.starts_with("define ") || l.trim_start().starts_with("call "))
        .map(|l| {
            let l = l.trim();
            // `define ... @name(` / `call ... @name(`, without attributes.
            l.split_once('(').map_or(l, |(head, _)| head).to_owned()
        })
        .collect();
    v.sort();
    v
}

/// `-fsyntax-only` of `file` in `dir`: (exit code, stderr).
fn syntax(dir: &Path, flags: &[&str], file: &str) -> (i32, String) {
    let (code, _, err) = kiln_out(dir, &[flags, &["-fsyntax-only", file]].concat());
    (code, err)
}

/// One single-unit shape: its source and the symbols its module defines and
/// calls (clang 19 and 22 emit the same).
type IrShape = (&'static str, &'static str, &'static [&'static str]);

const IR_SHAPES: &[IrShape] = &[
    (
        "static",
        "template <class T> struct C { friend void fresh(int); };\n\
         static void fresh(int) {}\n\
         void g() { fresh(1); }\n",
        &[
            "call void @_ZL5freshi",
            "define dso_local void @_Z1gv",
            "define internal void @_ZL5freshi",
        ],
    ),
    (
        "static in a namespace",
        "namespace n { template <class T> struct C { friend void fresh(int); }; }\n\
         namespace n { static void fresh(int) {} }\n\
         void g() { n::fresh(1); }\n",
        &[
            "call void @_ZN1nL5freshEi",
            "define dso_local void @_Z1gv",
            "define internal void @_ZN1nL5freshEi",
        ],
    ),
    (
        "extern C",
        "template <class T> struct C { friend void fresh(int); };\n\
         extern \"C\" void fresh(int) {}\n\
         void g() { fresh(1); }\n",
        &["call void @fresh", "define dso_local void @_Z1gv", "define dso_local void @fresh"],
    ),
    (
        "extern C block, then a call through another declaration",
        "template <class T> struct C { friend void fresh(int); };\n\
         extern \"C\" { void fresh(int) {} }\n\
         extern \"C\" void fresh(int);\n\
         void g() { fresh(1); }\n",
        &["call void @fresh", "define dso_local void @_Z1gv", "define dso_local void @fresh"],
    ),
    (
        "unused static",
        "template <class T> struct C { friend void fresh(int); };\n\
         static void fresh(int) {}\n\
         void g() {}\n",
        &["define dso_local void @_Z1gv"],
    ),
];

/// The keys (`Ast::entity_key`) of the written functions named `fresh` in
/// the unit `cl` compiles, and whether its friend answers
/// `NewFriendOnly` of itself.
fn fresh_keys(cl: &[&str]) -> (usize, bool) {
    let cl: Vec<String> = cl.iter().map(|&s| s.to_owned()).collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let mut keys = Vec::new();
        let mut new_friend = false;
        for d in ast.decls.ids() {
            let n = ast.decls.get(d);
            if ast.instantiated_from(d).is_some() {
                continue;
            }
            if n.kind() == DeclKind::Friend {
                if let FriendEntity::NewFriendOnly(f) = ast.friend_entity(d) {
                    new_friend |= ast.pattern_friend_declared(f).is_some();
                }
                continue;
            }
            let mut name = String::new();
            AstNames::new(ast).write_decl_name(d, false, &mut name);
            if n.kind() == DeclKind::Function && name.rsplit("::").next() == Some("fresh") {
                keys.push(ast.entity_key(d));
            }
        }
        keys.sort();
        keys.dedup();
        (keys.len(), new_friend)
    })
    .unwrap();
    r.value.unwrap()
}

/// WP-5134 review F7: a `static` or `extern "C"` definition after the
/// friend keeps its internal or C language linkage (`@_ZL5freshi`,
/// `@_ZN1nL5freshEi`, `@fresh`, as clang 19 and 22 emit, not the external
/// `@_Z5freshi` of a join), an unused `static` definition emits nothing,
/// and the friend still keys the entity.
#[test]
fn later_definitions_keep_their_own_linkage() {
    let dir = scratch("pattern-friend-linkage");
    for &(case, src, want) in IR_SHAPES {
        std::fs::write(dir.join("t.cpp"), src).unwrap();
        let path = dir.join("t.cpp");
        for compat in COMPATS {
            let ctx = format!("{case} {compat}");
            assert_eq!(symbols(&ir(&dir, &["-std=c++20", compat, "t.cpp"])), want, "{ctx}");
            let cl = ["-std=c++20", compat, "-fsyntax-only", path.to_str().unwrap()];
            assert_eq!(fresh_keys(&cl), (1, true), "{ctx}");
        }
    }
}

/// Each of two units defines `static void fresh(int)` after a shared
/// header's friend: two internal functions, so the program links and runs
/// (a join made both external: a multiple-definition link error).
#[test]
fn two_units_with_static_definitions_after_a_header_friend_link() {
    let dir = scratch("pattern-friend-two-units");
    std::fs::write(
        dir.join("h.h"),
        "#pragma once\ntemplate <class T> struct C { friend void fresh(int); };\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("a.cpp"),
        "#include \"h.h\"\nstatic int seen;\nstatic void fresh(int x) { seen = x; }\n\
         int a() { fresh(2); return seen; }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.cpp"),
        "#include \"h.h\"\nstatic int seen;\nstatic void fresh(int x) { seen = x; }\n\
         int a();\nint main() { fresh(3); return a() + seen == 5 ? 0 : 1; }\n",
    )
    .unwrap();
    for compat in COMPATS {
        let (code, _, err) =
            kiln_out(&dir, &["-std=c++20", compat, "a.cpp", "b.cpp", "-o", "two.out"]);
        assert_eq!(code, 0, "{compat}: {err}");
        let run = Command::new(dir.join("two.out")).status().unwrap();
        assert_eq!(run.code(), Some(0), "{compat}");
    }
}

/// The friend in a precompiled header, restored from its snapshot or
/// replayed: the unit's later `static` and `extern "C"` definitions are
/// emitted as without the PCH.
#[test]
fn a_header_friend_through_a_pch_leaves_the_linkage_alone() {
    let dir = scratch("pattern-friend-linkage-pch");
    std::fs::write(
        dir.join("p.h"),
        "#pragma once\nnamespace n { template <class T> struct C { friend void fresh(int); }; }\n\
         template <class T> struct D { friend void cfresh(int); };\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "namespace n { static void fresh(int) {} }\nextern \"C\" void cfresh(int) {}\n\
         void g() { n::fresh(1); cfresh(2); }\n",
    )
    .unwrap();
    let want = [
        "call void @_ZN1nL5freshEi",
        "call void @cfresh",
        "define dso_local void @_Z1gv",
        "define dso_local void @cfresh",
        "define internal void @_ZN1nL5freshEi",
    ];
    for compat in COMPATS {
        let std = ["-std=c++20", compat];
        let (code, _, err) =
            kiln_out(&dir, &[&std[..], &["-x", "c++-header", "p.h", "-o", "p.pch"]].concat());
        assert_eq!(code, 0, "{compat}: {err}");
        let replay = ["-fno-kiln-pch-snapshot", "-x", "c++-header", "p.h", "-o", "pr.pch"];
        let (code, _, err) = kiln_out(&dir, &[&std[..], &replay].concat());
        assert_eq!(code, 0, "{compat}: {err}");
        let included = ir(&dir, &[&std[..], &["-include", "p.h", "use.cpp"]].concat());
        assert_eq!(symbols(&included), want, "{compat} -include");
        let (code, out, err) = kiln_out(
            &dir,
            &[
                &std[..],
                &["-include-pch", "p.pch", "-S", "-emit-llvm", "-O0", "-o", "-"],
                &["use.cpp"],
            ]
            .concat(),
        );
        assert_eq!(code, 0, "{compat}: {err}");
        assert!(err.contains("snapshot-timing: restore"), "{compat}: {err}");
        assert_eq!(symbols(&out), want, "{compat} snapshot");
        let replayed = ir(&dir, &[&std[..], &["-include-pch", "pr.pch", "use.cpp"]].concat());
        assert_eq!(symbols(&replayed), want, "{compat} replay");
    }
}

/// The friend in a module interface, a `static` and a plain definition in
/// its implementation unit (attached to the module, so keyed by the
/// friend): the `static` one internal, the plain one owned by the module
/// (`W2pm`), as clang 19 and 22 emit, for module files of kind 1 and 2.
#[test]
fn a_module_interface_friend_leaves_the_linkage_alone() {
    let dir = scratch("pattern-friend-linkage-module");
    std::fs::write(
        dir.join("pm.cppm"),
        "export module pm;\nexport namespace n { template <class T> struct C { friend void fresh(int); friend void plain(int); }; }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("impl.cpp"),
        "module pm;\nnamespace n { static void fresh(int) {} void plain(int) {} }\n\
         void g() { n::fresh(1); n::plain(2); }\n",
    )
    .unwrap();
    let want = [
        "call void @_ZN1nL5freshEi",
        "call void @_ZN1nW2pm5plainEi",
        "define dso_local void @_ZN1nW2pm5plainEi",
        "define dso_local void @_ZW2pm1gv",
        "define internal void @_ZN1nL5freshEi",
    ];
    for compat in COMPATS {
        for kind in KINDS {
            let ctx = format!("{compat} {kind:?}");
            let flags = [&["-std=c++20", compat][..], kind].concat();
            let (code, _, err) = kiln_out(
                &dir,
                &[&flags[..], &["--precompile", "pm.cppm", "-o", "pm.pcm"]].concat(),
            );
            assert_eq!(code, 0, "{ctx}: {err}");
            let got = ir(&dir, &[&flags[..], &["-fmodule-file=pm=pm.pcm", "impl.cpp"]].concat());
            assert_eq!(symbols(&got), want, "{ctx}");
        }
    }
}

/// One module export shape: the interface, the importer, and the error the
/// importer gets (`None`: it compiles).
type ExportShape = (&'static str, &'static str, &'static str, Option<&'static str>);

const EXPORT_SHAPES: &[ExportShape] = &[
    (
        "function",
        "export module m;\nexport namespace n { template <class T> class C { friend void fresh(int); }; }\n\
         namespace n { void fresh(int) {} }\n",
        "import m;\nvoid g() { n::fresh(1); }\n",
        Some("declaration of 'fresh' must be imported from module 'm' before it is required"),
    ),
    (
        "class template",
        "export module m;\nexport namespace n { template <class T> class C { template <class U> friend class Fresh; }; }\n\
         namespace n { template <class U> class Fresh {}; }\n",
        "import m;\nn::Fresh<int>* p;\n",
        Some("no template named 'Fresh' in namespace 'n'"),
    ),
    (
        "translation-unit scope",
        "export module m;\nexport template <class T> class C { friend void fresh(int); };\n\
         void fresh(int) {}\n",
        "import m;\nvoid g() { fresh(1); }\n",
        Some("use of undeclared identifier 'fresh'"),
    ),
    (
        "friend of a non-templated class",
        "export module m;\nexport namespace n { template <class T> class C { friend void fresh(int); }; }\n\
         namespace n { struct D { friend void fresh(int) {} }; void fresh(int); }\n",
        "import m;\nvoid g() { n::fresh(1); }\n",
        Some("declaration of 'fresh' must be imported from module 'm' before it is required"),
    ),
    (
        "reverse: the later declaration exported",
        "export module m;\nnamespace n { template <class T> class C { friend void fresh(int); template <class U> friend class Fresh; }; }\n\
         export namespace n { void fresh(int) {} template <class U> class Fresh {}; }\n",
        "import m;\nvoid g() { n::fresh(1); }\nn::Fresh<int>* p;\n",
        None,
    ),
    (
        "both exported",
        "export module m;\nexport namespace n { template <class T> class C { friend void fresh(int); template <class U> friend class Fresh; }; }\n\
         export namespace n { void fresh(int) {} template <class U> class Fresh {}; }\n",
        "import m;\nvoid g() { n::fresh(1); }\nn::Fresh<int>* p;\n",
        None,
    ),
];

/// WP-5134 review F8: the later declaration keeps its own module export,
/// so an importer cannot name a non-exported `n::fresh` or `n::Fresh<int>`
/// because the friend's class is exported, and an exported later
/// declaration is found whether or not the friend's class is; module files
/// of kind 1 and 2.
#[test]
fn a_later_declaration_keeps_its_own_module_export() {
    for (i, &(case, iface, user, error)) in EXPORT_SHAPES.iter().enumerate() {
        let dir = scratch(&format!("pattern-friend-export-{i}"));
        std::fs::write(dir.join("m.cppm"), iface).unwrap();
        std::fs::write(dir.join("use.cpp"), user).unwrap();
        for compat in COMPATS {
            for kind in KINDS {
                let ctx = format!("{case} {compat} {kind:?}");
                let flags = [&["-std=c++20", compat][..], kind].concat();
                let (code, _, err) = kiln_out(
                    &dir,
                    &[&flags[..], &["--precompile", "m.cppm", "-o", "m.pcm"]].concat(),
                );
                assert_eq!(code, 0, "{ctx}: {err}");
                let (code, err) =
                    syntax(&dir, &[&flags[..], &["-fmodule-file=m=m.pcm"]].concat(), "use.cpp");
                match error {
                    Some(e) => {
                        assert_ne!(code, 0, "{ctx}: accepted");
                        assert!(err.contains(&format!("error: {e}")), "{ctx}: {err}");
                    }
                    None => assert_eq!(code, 0, "{ctx}: {err}"),
                }
            }
        }
    }
}

/// The first-declaration rules read the later declaration's own chain: a
/// contract on it is on the first declaration ([dcl.contract.func]/3), a
/// later `extern "C"` variable of the same name conflicts with its C
/// function ([dcl.link]/6), and a used undefined `static` declaration
/// warns (`-Wundefined-internal`), as without the friend.
#[test]
fn first_declaration_rules_read_the_later_declaration() {
    let dir = scratch("pattern-friend-first-rules");
    let friend = "template <class T> struct C { friend void fresh(int); };\n";
    let cases: &[(&str, &str, i32, Option<&str>)] = &[
        (
            "contract",
            "void fresh(int x) pre(x > 0);\nvoid fresh(int x) pre(x > 0) {}\nvoid g() { fresh(1); }\n",
            0,
            None,
        ),
        (
            "C language linkage conflict",
            "extern \"C\" void fresh(int) {}\nnamespace q { extern \"C\" int fresh; }\n",
            1,
            Some("3:30: error: redefinition of 'fresh' as different kind of symbol"),
        ),
        (
            "undefined internal",
            "static void fresh(int);\nvoid g() { fresh(1); }\n",
            0,
            Some(
                "2:13: warning: function 'fresh' has internal linkage but is not defined [-Wundefined-internal]",
            ),
        ),
    ];
    for &(case, later, want_code, want) in cases {
        std::fs::write(dir.join("t.cpp"), format!("{friend}{later}")).unwrap();
        for compat in COMPATS {
            let ctx = format!("{case} {compat}");
            let (code, err) = syntax(&dir, &["-std=c++26", compat], "t.cpp");
            assert_eq!(code, want_code, "{ctx}: {err}");
            match want {
                Some(w) => assert!(err.contains(&format!("t.cpp:{w}")), "{ctx}: {err}"),
                None => assert!(!err.contains("error") && !err.contains("warning"), "{ctx}: {err}"),
            }
        }
    }
}
