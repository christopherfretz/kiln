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
    "#ifndef ALT\nint f() {\n#else\nint va {\n#endif\n}",
    "#ifndef ALT\nint f() {\n#else\nauto va = [] {\n#endif\n}",
    "#ifndef ALT\n#define HEAD int f()\n#else\n#define HEAD int va\n#endif\nHEAD {}",
    "#ifndef ALT\n#define SUFFIX ()\n#else\n#define SUFFIX\n#endif\nint va SUFFIX {}",
    // A namespace alias or linkage declaration can precede the
    // initializer in the other definition of the very same head.
    "namespace other {}\n#ifndef ALT\n#define NAME inner\n#else\n#define NAME A = other; int va\n#endif\nnamespace NAME {}",
    "#ifndef ALT\n#define LANG \"C\"\n#else\n#define LANG \"C\" int va\n#endif\nextern LANG {}",
    // The colon starts the ctor-initializer ([class.base.init]). The
    // following member initializer's braces do not open the function.
    "struct S { int a; S(); };\nS::S() : a{1}\n#ifdef ALT\n{} int va\n#endif\n{}",
    "struct S { int a; S(); };\nS::S() :\n#ifdef ALT\na{1} {} int va\n#else\na{1}\n#endif\n{}",
    "struct S { int a; S(); };\n#ifndef ALT\n#define INIT a{1}\n#else\n#define INIT a{1} {} int va\n#endif\nS::S() : INIT {}",
    // The last handler ([except.pre]) or its parameter can be
    // replaced in a sibling arm even when both outer braces stay put.
    "int f() try { return 0; } catch (int) { return 1; }\n#ifdef ALT\n; int va\n#else\ncatch (...)\n#endif\n{}",
    "#ifndef ALT\n#define LAST catch (...)\n#else\n#define LAST ; int va\n#endif\nint f() try { return 0; } catch (int) { return 1; } LAST {}",
    "int f() try { return 0; } catch (int) { return 1; } catch (\n#ifdef ALT\nlong) { return 3; } int va\n#else\n...)\n#endif\n{}",
    "struct S { int a; S(); }; S::S() try : a{1} {} catch (int) {}\n#ifdef ALT\n; int va\n#else\ncatch (...)\n#endif\n{}",
    // The conditional in mid.h belongs to another file instance.
    "int f()\n#include \"mid.h\"\n{}",
    // [except.pre] The try-block and handler heads are in a header, but
    // the last body is in the includer. Its opening brace cannot bound a
    // scan of conditional directives in the header's source entry.
    "#include \"tryhead.h\"\n{}",
];

fn with_brace_headers(name: &str) -> scratch::ScratchDir {
    let dir = scratch::scratch(name);
    std::fs::write(dir.join("mid.h"), "#ifdef ALT\n; int va\n#endif\n").unwrap();
    std::fs::write(
        dir.join("tryhead.h"),
        "int f() try { return 0; } catch (int) { return 1; }\n#ifdef ALT\n; int va\n#else\ncatch (...)\n#endif\n",
    )
    .unwrap();
    dir
}

const COMPLETE: &[&str] = &[
    "",
    "int va {};",
    "auto va = [] { return 0; };",
    "int f() { return 0; }",
    "#define SUFFIX ()\nint f SUFFIX { return 0; }",
    "int f() {\n#ifndef ALT\nreturn 0;\n#endif\nreturn 1;\n}",
    "template<class T> T f() { return T{}; }",
    "struct S { int x{}; };",
    "struct S { int a; S(); }; S::S() : a{1} {}",
    "struct S { int a; S(); }; S::S() try : a{1} {} catch (...) {}",
    // The final compound statement is beyond the handler heads.
    "int f() try { return 0; } catch (int) { return 1; } catch (...) {\n#ifdef ALT\nreturn 2;\n#endif\nreturn 3;\n}",
    "namespace inner {}",
    "extern \"C\" {}",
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
    let dir = with_brace_headers("wp5350-init");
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

// The synthesized coroutine wrapper does not change the written
// function-body boundaries ([dcl.fct.def.coroutine]).
#[test]
fn wp5350_coroutine_compound_ends_the_function() {
    let dir = scratch::scratch("wp5350-coroutine");
    let head = "struct T {
    struct promise_type {
        T get_return_object() { return {}; }
        std::suspend_never initial_suspend() noexcept { return {}; }
        std::suspend_never final_suspend() noexcept { return {}; }
        void return_void() {}
        void unhandled_exception() {}
    };
};
T co() { co_return; }";
    let src = format!("#include <coroutine>\n{}", source(head));
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &["-UALT"], &src, scope, |u| check(&u, &src, true));
        }
    }
    let mut pasted = src;
    pasted.insert_str(cut_offset(&pasted), "namespace pasted { int x; }\n");
    for clang in ["clang++-19", "clang++-22"] {
        if Command::new(clang).arg("--version").output().is_ok() {
            compile_with_clang(clang, &dir, &pasted, &["-UALT"]);
            compile_with_clang(clang, &dir, &pasted, &["-DALT"]);
        }
    }
}

#[test]
fn wp5350_native_paste_needs_the_conditional_semicolon() {
    let dir = with_brace_headers("wp5350-native");
    for clang in ["clang++-19", "clang++-22"] {
        if Command::new(clang).arg("--version").output().is_err() {
            continue;
        }
        for head in INPUTS {
            let mut src = source(head);
            // Both original configurations are valid. Inserting between
            // the two semicolons breaks precisely the one lacking the first.
            compile_with_clang(clang, &dir, &src, &["-UALT"]);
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

// Reduced header pattern: the inactive first definition ends with an
// unprovable skipped function-try-block brace. The next inactive arm is
// impossible because its literal include was conclusively NotFound.
const INHERITED: &str = "namespace num {
#ifdef USE_FIRST
int first() try { return 1; } catch (...) { return 2; }
#else
int first() { return 0; }
#endif
#ifdef USE_SECOND
#include \"wp5350-does-not-exist.h\"
int second() { return 1; }
#else
int second() { return 0; }
#endif
}
";

fn with_resolved(src: &str, inspect: impl Fn(&Unit<'_>) + Sync) {
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch::scratch("wp5350-inherited");
    let path = dir.join("unit.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let mut opts = FrontEndOptions::default();
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        opts.pp_record_resolve_skipped = true;
        opts.decl_extents = true;
        let args = vec![
            "-std=c++20".into(),
            compat.into(),
            "-fsyntax-only".into(),
            path.to_string_lossy().into_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |fe| {
            super::wp6968::front(fe);
            let pp = fe.pp.record().unwrap();
            assert_eq!(pp.skipped_inclusions().len(), 1);
            assert!(matches!(
                pp.skipped_inclusions()[0].resolution,
                kiln_pp::SkippedIncResolution::NotFound
            ));
            inspect(&Unit { ast: fe.ast, sm: fe.sm, pp, main: fe.main_file.unwrap() });
        })
        .unwrap();
        assert_eq!((report.errors, report.driver_errors), (0, 0));
        assert!(report.value.is_some());
    }
}

#[test]
fn wp5350_inherited_edge_keeps_the_original_receipt() {
    use super::{PlacementHazardRule, WaivedArmTarget, placement_hazards};
    let cut = INHERITED.rfind("int second()").unwrap();
    with_resolved(INHERITED, |u| {
        assert!(u.at_opts(cut, &PlacementOptions::off()).is_err());
        assert!(u.at_opts(cut, &PlacementOptions::with_a5_discover_all()).is_err());
        let policy = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
        let ev = u.at_opts(cut, &policy).unwrap();
        assert_eq!(ev, u.at_opts(cut, &PlacementOptions::with_a6()).unwrap());
        assert_eq!(ev, u.check_in_opts(u.main, cut, u.ns("num"), &policy).unwrap());
        let arms = ev.assumed_observed_arms.known().unwrap();
        assert_eq!(arms.len(), 1);
        assert!(matches!(arms.first(), Some(WaivedArmTarget::ConditionalArm {
            chain_id: 0, arm_index: 0, condition_text, ..
        }) if condition_text == "#ifdef USE_FIRST"));
        // Checking just the aggregate would miss a dropped receipt on
        // the inherited edge: the previous chain also needs this arm.
        let report =
            placement_hazards(u.ast, u.sm, u.pp, u.main, u32::try_from(cut).unwrap(), &policy);
        let chain = kiln_pp::CondIx::from_index(3);
        let arm = kiln_pp::CondIx::from_index(4);
        assert!(
            report.waived_hazards().any(|h| h.rule == PlacementHazardRule::R4H2Chain
                && h.reason == R::ConditionalArmChangesScope { chain, arm }
                && h.a6_receipt == ev.assumed_observed_arms),
            "{report}"
        );
    });
}

#[test]
fn wp5350_inherited_edge_cannot_repair_a_dirty_live_entry() {
    let src = INHERITED
        .replace("int first() { return 0; }", "int va {}")
        .replace("int second() { return 0; }", ";");
    let cut = cut_offset(&src);
    with_resolved(&src, |u| {
        let chain = kiln_pp::CondIx::from_index(3);
        for policy in [
            PlacementOptions::off(),
            PlacementOptions::with_a6(),
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
        ] {
            assert_eq!(
                u.at_opts(cut, &policy).unwrap_err(),
                R::ConditionalArmChangesScope { chain, arm: chain }
            );
        }
    });
}

#[test]
fn wp5350_skipped_namespace_name_must_be_plain() {
    let dir = scratch::scratch("wp5350-name");
    let src = "namespace other {}
#ifdef ALT
#define NAME A = ::other; int va
#else
#define NAME inner
#endif
namespace num {
#ifdef OTHER
namespace NAME {}
#else
int vz;
#endif
#ifndef ALT
;
#endif
;
int tail();
}
";
    let cut = cut_offset(src);
    for level in [19, 22] {
        let clang = format!("clang++-{level}");
        if Command::new(&clang).arg("--version").output().is_ok() {
            let mut paste = src.to_owned();
            paste.insert_str(cut, "namespace pasted { int x; }\n");
            compile_with_clang(&clang, &dir, src, &["-DOTHER", "-DALT"]);
            compile_with_clang(&clang, &dir, &paste, &["-DOTHER", "-UALT"]);
            let cmd = Command::new(&clang)
                .args(["-std=c++20", "-fsyntax-only", "-DOTHER", "-DALT"])
                .arg(dir.join("check.cpp"))
                .output()
                .unwrap();
            assert!(
                !cmd.status.success()
                    && String::from_utf8_lossy(&cmd.stderr).contains("expected ';'")
            );
        }
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(
                &dir,
                &format!("-fclang-compat={level}"),
                &["-UALT", "-UOTHER"],
                src,
                scope,
                |u| {
                    let off = PlacementOptions::off();
                    assert!(matches!(
                        u.check_opts(u.main, cut, &off),
                        Err(R::ConditionalArmChangesScope { .. })
                    ));
                    assert!(matches!(
                        u.check_in_opts(u.main, cut, u.ns("num"), &off),
                        Err(R::ConditionalArmChangesScope { .. })
                    ));
                },
            );
        }
    }
}
