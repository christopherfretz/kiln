//! Step 7 open names from value tests, including rescans in inactive text.

use std::path::Path;
use std::process::Command;

use super::{PpRecordScope, R, before, compile_with_clang, scratch, with_front_end};

const FRAME: &str = "namespace legacy { int HAVE_Z; int moved(); }\n";
const INITIALIZER: &str = "namespace legacy { int value = HAVE_Z; int moved(); }\n";
const ATTACK: &str = "-DHAVE_Z=x; } namespace shifted { int y";

const ALIAS: &str = "#define HAVE_Z stable\n#if HAVE_Z\n#endif\n";

fn check(dir: &Path, label: &str, source: &str, flags: &[&str], admits: bool) {
    let cut = before(source, "int moved();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir, compat, flags, source, scope, |u| {
                let verdict = u.at(cut);
                let ctx = format!("{label} {compat} {scope:?}: {verdict:?}\n{source}");
                if admits {
                    assert_eq!(
                        verdict.unwrap_or_else(|_| panic!("{ctx}")).opening,
                        u.ns("legacy"),
                        "{ctx}"
                    );
                } else {
                    assert!(matches!(verdict, Err(R::ConditionalArmChangesScope { .. })), "{ctx}");
                }
            });
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Site {
    Direct,
    SkippedInclude,
    UnconfirmedGuard,
}

fn site_source(dir: &Path, site: Site, body: &str) -> String {
    // Read the platform header in every form, even if the user site is skipped.
    let include = "#include <dead.h>\n";
    if let Some(rest) = body.strip_prefix(include) {
        return format!("{include}{}", site_source(dir, site, rest));
    }
    match site {
        Site::Direct => body.to_owned(),
        Site::SkippedInclude => {
            std::fs::write(dir.join("site.h"), body).unwrap();
            "#ifdef ENTER_SITE\n#include \"site.h\"\n#endif\n".into()
        }
        Site::UnconfirmedGuard => {
            // The nonempty controlling definition disqualifies this A4
            // candidate. Evaluate the inner test in the observed command.
            let live = body.replace("#if 1\n#elif ", "#if ");
            let header = format!("#ifndef SKIP_TEST\n#define SKIP_TEST 1\n{live}#endif\n");
            std::fs::write(dir.join("site.h"), header).unwrap();
            "#include \"site.h\"\n".into()
        }
    }
}

fn platform(dir: &Path) -> String {
    let sys = dir.join("sys");
    std::fs::create_dir_all(&sys).unwrap();
    std::fs::write(sys.join("dead.h"), "#if 0\n#define HAVE_Z 1\n#endif\n").unwrap();
    std::fs::write(sys.join("late.h"), "#define HAVE_Z 1\n").unwrap();
    format!("-isystem{}", sys.display())
}

// A live numeric definition must occur in an initializer. Using a bare
// identifier as its replacement would independently test that identifier.
fn twin_frame(label: &str, site: Site) -> (&'static str, &'static str) {
    if label == "R3" && site != Site::SkippedInclude {
        (INITIALIZER, "-DHAVE_Z=0; } namespace shifted { int y")
    } else {
        (FRAME, ATTACK)
    }
}

fn twins(mut run: impl FnMut(&str, &str, &str)) {
    for (label, setup, test, tail) in [
        ("R1", "#if 0\n#define HAVE_Z 1\n#endif\n", "HAVE_Z", ""),
        ("R2", "", "HAVE_Z", "#undef HAVE_Z\n#define HAVE_Z 1\n"),
        ("R3", "#ifndef NO_Z\n#define HAVE_Z 1\n#endif\n", "HAVE_Z", ""),
        ("R4", "", "HAVE_Z", "#define HAVE_Z 1\n"),
        (
            "R6",
            "#if defined(A)\n#define HAVE_Z 1\n#elif defined(B)\n#define HAVE_Z 2\n#endif\n",
            "HAVE_Z",
            "",
        ),
        ("R7", "#define T HAVE_Z\n", "T", ""),
        ("R8", "#ifdef ALT\n#define T HAVE_Z\n#else\n#define T 0\n#endif\n", "T", ""),
        ("R9", "#define G(x) x\n#define T G(HAVE_Z)\n", "T", ""),
        ("R14-dead", "#include <dead.h>\n", "HAVE_Z", ""),
        ("R14-late", "", "HAVE_Z", "#include <late.h>\n"),
    ] {
        run(label, &format!("{setup}#if 1\n#elif {test}\n#endif\n"), tail);
    }
    run("R5", "#ifdef A\n#define HAVE_Z 1\n#elif HAVE_Z\n#endif\n", "");
}

#[test]
fn wp5332_unbound_value_tests_open_the_cut() {
    let dir = scratch::scratch("wp5332-reach");
    let sys = platform(&dir);
    twins(|label, body, tail| {
        for site in [Site::Direct, Site::SkippedInclude, Site::UnconfirmedGuard] {
            let prefix = site_source(&dir, site, body);
            let (frame, _) = twin_frame(label, site);
            let source = format!("{prefix}{frame}{tail}");
            let label = format!("{label} {site:?}");
            check(&dir, &label, &source, &[&sys], false);
            // Isolate the open name from any other reason to reject the header.
            let control =
                source.replace(frame, "namespace legacy { int unrelated; int moved(); }\n");
            check(&dir, &label, &control, &[&sys], true);
        }
    });
}

#[test]
fn wp5332_native_placement_witnesses() {
    let dir = scratch::scratch("wp5332-native");
    let sys = platform(&dir);
    let clangs: Vec<_> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|clang| Command::new(clang).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");
    for clang in &clangs {
        let renamed = format!("{ALIAS}{FRAME}auto witness = &legacy::renamed;\n");
        compile_with_clang(clang, &dir, &renamed, &["-Dstable=renamed"]);
        let bound =
            format!("#define stable stable\n{ALIAS}{FRAME}auto witness = &legacy::stable;\n");
        compile_with_clang(clang, &dir, &bound, &[]);
    }
    twins(|label, body, tail| {
        for site in [Site::Direct, Site::SkippedInclude, Site::UnconfirmedGuard] {
            // The direct sibling #elif would evaluate the injected tokens.
            // Both skipped forms avoid evaluating it in the second configuration.
            if label == "R5" && site == Site::Direct {
                continue;
            }
            let prefix = site_source(&dir, site, body);
            let (frame, attack) = twin_frame(label, site);
            let source = format!("{prefix}{frame}{tail}");
            let mut flags = vec![sys.as_str(), attack];
            if label == "R3" {
                flags.push("-DNO_Z");
            } else if label == "R8" {
                flags.push("-DALT");
            }
            if site == Site::UnconfirmedGuard {
                flags.push("-DSKIP_TEST");
            }
            for clang in &clangs {
                let before = format!("{source}auto witness = &legacy::moved;\n");
                let after = format!("{source}auto witness = &shifted::moved;\n");
                compile_with_clang(clang, &dir, &before, &[&sys]);
                compile_with_clang(clang, &dir, &after, &flags);
            }
        }
    });
}

#[test]
fn wp5332_dominating_definitions_bind_value_tests() {
    let dir = scratch::scratch("wp5332-user");
    std::fs::write(
        dir.join("config.h"),
        "#ifndef CONFIG_H\n#define CONFIG_H\n#define LLVM_ENABLE_THREADS 1\n#endif\n",
    )
    .unwrap();
    // C1: the definition binds HAVE_Z, but rescanning its replacement
    // reaches stable. The original alias stays open until stable also binds.
    let alias = format!("{ALIAS}{FRAME}");
    check(&dir, "C1-open-alias", &alias, &[], false);
    let bound = format!("#define stable stable\n{alias}");
    check(&dir, "C1-bound-alias", &bound, &[], true);
    for (label, config, member) in [
        ("C1", "#define HAVE_Z 1\n#if HAVE_Z\n#endif\n", "int v = HAVE_Z;"),
        ("C2", "#ifdef A\n#define N 1\n#if N\n#endif\n#endif\n", "int N;"),
        (
            "C3",
            "#include \"config.h\"\n#if LLVM_ENABLE_THREADS\n#endif\n",
            "int threads() { return LLVM_ENABLE_THREADS; }",
        ),
        (
            "C4",
            "#ifdef ALT\n#define HAVE_Z 1\n#else\n#define HAVE_Z 0\n#endif\n#if HAVE_Z\n#endif\n",
            "int v = HAVE_Z;",
        ),
        (
            "C4-error",
            "#ifndef ALT\n#define HAVE_Z 1\n#else\n#error unsupported\n#endif\n#if HAVE_Z\n#endif\n",
            "int v = HAVE_Z;",
        ),
    ] {
        let source = format!("{config}namespace legacy {{ {member} int moved(); }}\n");
        check(&dir, label, &source, &[], true);
        if label == "C2" {
            let live = source.replace("int N;", "int value = N;");
            check(&dir, label, &live, &["-DA"], true);
        } else if label == "C4" {
            check(&dir, label, &source, &["-DALT"], true);
        }
    }
}

#[test]
fn wp5332_live_platform_and_feature_operands_stay_closed() {
    let dir = scratch::scratch("wp5332-platform");
    for (label, config, member) in [
        (
            "C5-predefined",
            "#if __GNUC__ >= 4 && __cplusplus >= 201703L\n#endif\n",
            "long v = __GNUC__ + __cplusplus;",
        ),
        ("C5-climits", "#include <climits>\n#if CHAR_BIT == 8\n#endif\n", "int bits = CHAR_BIT;"),
        (
            "C5-cstdlib",
            "#include <cstdlib>\n#if __GLIBC_PREREQ(2, 17)\n#endif\n",
            "int version = __GLIBC_PREREQ(2, 17);",
        ),
        (
            "C6-two-arm",
            "#ifdef __has_cpp_attribute\n#define LLVM_HAS_CPP_ATTRIBUTE(x) __has_cpp_attribute(x)\n#else\n#define LLVM_HAS_CPP_ATTRIBUTE(x) 0\n#endif\n#if LLVM_HAS_CPP_ATTRIBUTE(nodiscard)\n#define FLAG 1\n#else\n#define FLAG 0\n#endif\n",
            "int v = FLAG;",
        ),
        (
            "C6-wrapper",
            "#define HAS(x) __has_cpp_attribute(x)\n#if HAS(nodiscard)\n#endif\n",
            "int nodiscard;",
        ),
        (
            "C6-fallback",
            "#ifndef __has_builtin\n#define __has_builtin(x) 0\n#endif\n#if __has_builtin(__builtin_unreachable)\n#endif\n",
            "void f() { __builtin_unreachable(); }",
        ),
        (
            "C7",
            "#define HAS_TBB __has_include(<tbb/tbb.h>)\n#if 1\n#elif HAS_TBB\n#endif\n",
            "int tbb; int h;",
        ),
    ] {
        let source = format!("{config}namespace legacy {{ {member} int moved(); }}\n");
        check(&dir, label, &source, &[], true);
    }
}

#[test]
fn wp5332_binding_uses_includer_arms_and_instance_order() {
    let dir = scratch::scratch("wp5332-includers");
    let sys = platform(&dir);
    std::fs::write(dir.join("def.h"), "#define HAVE_Z 1\n").unwrap();
    std::fs::write(dir.join("test.h"), "#if HAVE_Z\n#endif\n").unwrap();
    std::fs::write(dir.join("sys/maybe.h"), "#ifdef READY\n#define HAVE_Z 1\n#endif\n").unwrap();
    std::fs::write(dir.join("sys/reset.h"), "#undef HAVE_Z\n").unwrap();
    std::fs::write(dir.join("sys/redefine.h"), "#undef HAVE_Z\n#define HAVE_Z 1\n").unwrap();
    for (label, prefix, admits) in [
        ("same_arm", "#ifdef A\n#include \"def.h\"\n#include \"test.h\"\n#endif\n", true),
        ("sibling", "#ifdef A\n#include \"def.h\"\n#else\n#include \"test.h\"\n#endif\n", false),
        ("late", "#include \"test.h\"\n#include \"def.h\"\n", false),
        ("dominates_skipped", "#include \"def.h\"\n#ifdef B\n#include \"test.h\"\n#endif\n", true),
        (
            "skipped_does_not_bind",
            "#ifdef B\n#include \"def.h\"\n#include \"test.h\"\n#endif\n",
            false,
        ),
        (
            "second_live",
            "#include <maybe.h>\n#define READY 1\n#include <maybe.h>\n#if HAVE_Z\n#endif\n",
            true,
        ),
        (
            "second_too_late",
            "#include <maybe.h>\n#if HAVE_Z\n#endif\n#define READY 1\n#include <maybe.h>\n",
            false,
        ),
        ("reset_then_define", "#include <redefine.h>\n#if HAVE_Z\n#endif\n", true),
        (
            "late_redefinition",
            "#include <late.h>\n#include <reset.h>\n#if HAVE_Z\n#endif\n#include <late.h>\n",
            false,
        ),
        ("user_undef", "#undef HAVE_Z\n#include <late.h>\n#if HAVE_Z\n#endif\n", false),
        ("platform_undef", "#include <late.h>\n#include <reset.h>\n#if HAVE_Z\n#endif\n", false),
    ] {
        let frame = if matches!(label, "skipped_does_not_bind" | "platform_undef") {
            FRAME
        } else {
            INITIALIZER
        };
        let source = format!("{prefix}{frame}");
        let mut flags = vec![sys.as_str()];
        if matches!(label, "same_arm" | "sibling") {
            flags.push("-DA");
        }
        check(&dir, label, &source, &flags, admits);
    }
}

#[test]
fn wp5332_cached_skipped_child_binds_at_each_outer_include() {
    let dir = scratch::scratch("wp5332-cached-child");
    std::fs::write(dir.join("child.h"), "#if HAVE_Z\n#endif\n").unwrap();
    std::fs::write(dir.join("wrapper.h"), "#include \"child.h\"\n").unwrap();
    let first = "#ifdef A\n#define HAVE_Z 1\n#ifdef B\n#include \"wrapper.h\"\n#endif\n#endif\n";
    let second = "#ifdef C\n#include \"wrapper.h\"\n#endif\n";
    // The first skipped site is inside the definition's arm. Replaying
    // the same cached child outside it must expose the unbound value test.
    check(&dir, "first", &format!("{first}{INITIALIZER}"), &["-DA"], true);
    check(&dir, "both", &format!("{first}{second}{INITIALIZER}"), &["-DA"], false);
}

// Evaluating the operator also creates a synthetic expansion named "<".
// The independent live-expansion check rejects that record on main. The
// inactive C7 case above isolates the static reach through the same body.
#[test]
fn wp5332_live_header_name_expansion_stays_unknown() {
    let dir = scratch::scratch("wp5332-live-header-name");
    let source = "#define HAS_TBB __has_include(<tbb/tbb.h>)\n#if HAS_TBB\n#endif\nnamespace legacy { int tbb; int h; int moved(); }\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], source, scope, |u| {
                assert!(matches!(u.at(before(source, "int moved();")), Err(R::UnknownText)));
            });
        }
    }
}

#[test]
fn wp5332_paste_consumption_requires_a_nonempty_neighbour() {
    let dir = scratch::scratch("wp5332-paste");
    for (label, defs, expr, admit) in [
        ("suffix", "#define F(x) x ## U\n", "F(42)", true),
        ("digraph", "#define F(x) x %:%: U\n", "F(42)", true),
        ("prefix", "#define F(x) U ## x\n", "F(42)", true),
        ("forward", "#define F(x) G(x, 0)\n#define G(v, s) v ## U\n", "F(42)", true),
        ("empty", "#define F(x) x ## U\n", "F()", false),
        ("two_calls", "#define F(x) x ## U\n", "F(42) || F()", false),
        (
            "late_empty",
            "#define F(x) G(x)\n#define G(v) v ## U\n#define OTHER F()\n",
            "OTHER || F(42)",
            false,
        ),
        (
            "forward_empty",
            "#define F(x) G(x)\n#define G(v) v ## U\n#define GONE\n",
            "F(GONE)",
            false,
        ),
        ("ordinary_use", "#define F(x) x ## U + U\n", "F(42)", false),
    ] {
        let src = format!(
            "{defs}#if 1\n#elif {expr}\n#endif\nnamespace legacy {{ int U; int moved(); }}\n"
        );
        check(&dir, label, &src, &[], admit);
    }
    // WP-5333 must open the product HAVE_Z formed from these pieces.
    // Neither HA nor VE_Z alone is a use of the product.
    let src = format!("#define MK HA ## VE_Z\n#if 1\n#elif MK\n#endif\n{FRAME}");
    check(&dir, "product-gap", &src, &[], true);
}

#[test]
fn wp5332_exemptions_do_not_hide_unbound_operands() {
    let dir = scratch::scratch("wp5332-exemptions");
    for (label, config) in [
        ("late_wrapper", "#if 1\n#elif W(HAVE_Z)\n#endif\n#define W(x) __has_cpp_attribute(x)\n"),
        (
            "nested_wrapper",
            "#define W(x) __has_cpp_attribute(x)\n#define ID(x) x\n#if 1\n#elif ID(W(HAVE_Z))\n#endif\n",
        ),
        ("separate_use", "#define W(x) __has_cpp_attribute(x)\n#if W(HAVE_Z) || HAVE_Z\n#endif\n"),
        ("va_opt", "#define F(...) HAVE_Z ## __VA_OPT__(extra)\n#if 1\n#elif F()\n#endif\n"),
    ] {
        check(&dir, label, &format!("{config}{FRAME}"), &[], false);
    }
}
