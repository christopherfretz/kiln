//! WP-5350: a closing initializer brace does not complete a declaration
//! ([dcl.pre], [dcl.init.list], [expr.prim.lambda]). The first semicolon
//! can belong to a conditional arm in this command and be absent in another.
use std::process::Command;

use super::{
    PlacementOptions, PpRecordScope, R, Unit, compile_with_clang, scratch, with_front_end,
};

const INPUTS: &[&str] = &[
    "int va {}",
    "decltype(0) va {}",
    "auto va = [] { return 0; }",
    "int va = {0}",
    "int va[2][2] {{1, 2}, {3, 4}}",
    "struct S { int x; }; S va {.x = 1}",
    "struct S { int x{}; }; S va {}",
    "struct S { static int x; }; int S::x {}",
    "struct S { int (*f)(); }; S va {[] { return 1; }}",
    "auto va = []<class T>(T x) { return T{x}; }",
    "int va <%%>",
    "struct S {}",
    "enum E { zero }",
    "#ifndef ALT\nint f()\n#else\nint va\n#endif\n{}",
    "#ifndef ALT\nint f()\n#else\nauto va = []\n#endif\n{}",
];

const COMPLETE: &[&str] = &[
    "",
    "int va {};",
    "auto va = [] { return 0; };",
    "int f() { return 0; }",
    "template<class T> T f() { return T{}; }",
    "struct S { int x{}; };",
    "enum E { zero };",
    "namespace inner { int n; }",
    "extern \"C\" { int f(); }",
];

fn source(head: &str) -> String {
    format!("namespace num {{\n{head}\n#ifndef ALT\n;\n#endif\n;\nint tail();\n}}\n")
}

fn cut_offset(src: &str) -> usize {
    src.rfind("#endif\n").unwrap() + "#endif\n".len()
}

fn check(u: &Unit<'_>, src: &str, accept: bool) {
    let cut = cut_offset(src);
    let opener = u.sm.loc(u.main, u32::try_from(src.rfind("#ifndef ALT").unwrap()).unwrap());
    let chain =
        kiln_pp::CondIx::from_index(u.pp.conds().iter().position(|c| c.hash == opener).unwrap());
    for policy in [
        PlacementOptions::off(),
        PlacementOptions::with_a6(),
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
    ] {
        for result in
            [u.check_opts(u.main, cut, &policy), u.check_in_opts(u.main, cut, u.ns("num"), &policy)]
        {
            if accept {
                assert_eq!(result.unwrap().placement.opening, u.ns("num"), "{src}");
            } else {
                assert_eq!(
                    result.unwrap_err(),
                    R::ConditionalArmChangesScope { chain, arm: chain },
                    "{src}"
                );
            }
        }
    }
}

#[test]
fn wp5350_initializer_ends_only_at_semicolon() {
    let dir = scratch::scratch("wp5350-init");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for (cases, accept) in [(INPUTS, false), (COMPLETE, true)] {
                for head in cases {
                    let src = source(head);
                    with_front_end(&dir, compat, &["-UALT"], &src, scope, |u| {
                        check(&u, &src, accept);
                    });
                }
            }
        }
    }
}

#[test]
fn wp5350_native_paste_needs_the_conditional_semicolon() {
    let dir = scratch::scratch("wp5350-native");
    for clang in ["clang++-19", "clang++-22"] {
        if Command::new(clang).arg("--version").output().is_err() {
            continue;
        }
        for head in INPUTS {
            let mut src = source(head);
            // Both original configurations are valid. Inserting between
            // the two semicolons breaks precisely the one lacking the first.
            compile_with_clang(clang, &dir, &src, &["-DALT"]);
            src.insert_str(cut_offset(&src), "namespace pasted { int x; }\n");
            compile_with_clang(clang, &dir, &src, &["-UALT"]);
            let cmd = Command::new(clang)
                .args(["-std=c++20", "-fsyntax-only", "-DALT"])
                .arg(dir.join("check.cpp"))
                .output()
                .unwrap();
            let diagnostics = String::from_utf8_lossy(&cmd.stderr);
            assert!(
                !cmd.status.success() && diagnostics.contains("expected ';'"),
                "{clang} {head}: {diagnostics}"
            );
        }
    }
}
