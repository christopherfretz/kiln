//! WP-5350. Inspect the edge itself, before R1's independent pair checks
//! or the site's required namespace depth can mask an erroneous credit.
use super::{A6Deps, CondIx, ConfigScopeIndex, PpRecordScope, WaivedArmTarget};
use crate::front_end::{FrontEndOptions, run_front_end};
use crate::placement::source_instances;
use std::process::Command;

#[derive(Debug, Copy, Clone)]
enum Edge {
    Clean,
    Dirty,
    Inherited,
    NoReceipt,
}

// A directive with a trailing // EDGE marks the exact boundary. All
// fixtures are well-formed in both configurations, including the
// alternate ones where a different arm supplies a matching brace.
fn inspect(source: &str, header: &str, edge: Edge) {
    let dir = std::env::temp_dir().join(format!(
        "kiln-braces-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("unit.cpp");
    std::fs::write(&path, source).unwrap();
    std::fs::write(dir.join("edge.h"), header).unwrap();
    for level in [19, 22] {
        let clang = format!("clang++-{level}");
        for alt in ["-UALT", "-DALT"] {
            let output =
                Command::new(&clang).args(["-std=c++20", "-fsyntax-only", alt]).arg(&path).output();
            if let Ok(output) = output {
                assert!(
                    output.status.success(),
                    "{clang} {alt} {source}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
        }
        let args = [
            "-std=c++20".into(),
            format!("-fclang-compat={level}"),
            "-fsyntax-only".into(),
            "-UALT".into(),
            path.to_string_lossy().into_owned(),
        ];
        let opts = FrontEndOptions {
            pp_record: true,
            pp_record_scope: PpRecordScope::Full,
            pp_record_resolve_skipped: true,
            decl_extents: true,
            ..FrontEndOptions::default()
        };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let (ast, sm, pp) = (fe.ast, fe.sm, fe.pp.record().unwrap());
            let index = ast
                .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
                .unwrap();
            let cs = ConfigScopeIndex::build(ast, sm, pp, index, false, false);
            let ix = pp
                .conds()
                .iter()
                .position(|row| {
                    let (id, off) = sm.offset_of(row.hash).unwrap();
                    sm.text(id)[off as usize..].lines().next().unwrap().ends_with("// EDGE")
                })
                .map(CondIx::from_index)
                .unwrap();
            let (base, _) = sm.entry_bounds(pp.cond(ix).hash).unwrap();
            let scan = &cs.instances[&base];
            assert_eq!(
                scan.cond_boundary[&ix],
                matches!(edge, Edge::Clean),
                "{level} {edge:?}: {source}"
            );
            let deps = scan.cond_boundary_a6.get(&ix);
            match edge {
                Edge::Inherited => {
                    let Some(A6Deps::Known(set)) = deps else { panic!("{source} {deps:?}") };
                    assert_eq!(set.len(), 1);
                    assert!(matches!(set.first(), Some(WaivedArmTarget::ConditionalArm {
                        condition_text, ..
                    }) if condition_text == "#ifdef FIRST"));
                }
                Edge::NoReceipt => assert_eq!(deps, None, "{source}"),
                _ => {}
            }
        })
        .unwrap();
        assert_eq!((report.errors, report.driver_errors), (0, 0), "{source}");
        assert!(report.value.is_some());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn wp5350_independent_open_and_file_instance_edges() {
    for (head, expected) in [
        ("int va", Edge::Dirty),
        ("struct S", Edge::Clean),
        ("enum E", Edge::Clean),
        (
            "#ifdef ALT\n#define NAME S; int va\n#else\n#define NAME S\n#endif\nstruct NAME",
            Edge::Dirty,
        ),
        (
            "#ifdef ALT\n#define NAME E : int; int va\n#else\n#define NAME E\n#endif\nenum NAME",
            Edge::Dirty,
        ),
    ] {
        inspect(&format!("{head} {{\n#ifdef PROBE // EDGE\n#endif\n}};\n"), "", expected);
    }
    inspect("int f() { return 1; }\n#ifdef PROBE // EDGE\n#endif\n", "", Edge::Clean);
    inspect(
        "#include \"edge.h\"\n{ return 1; }\n#ifdef PROBE // EDGE\n#endif\n",
        "int f()\n",
        Edge::Dirty,
    );
    inspect(
        "int f() {\n#include \"edge.h\"\n",
        "return 1; }\n#ifdef PROBE // EDGE\n#endif\n",
        Edge::Dirty,
    );
}

#[test]
fn wp5350_skipped_pair_edges_are_local_to_one_arm() {
    inspect(
        "namespace other {}\n#ifdef ALT\n#define NAME A = other; int va\n#else\n#define NAME n\n#endif\n#ifdef ALT\nnamespace NAME {}\n#endif // EDGE\n;\n",
        "",
        Edge::Dirty,
    );
    let paired = "#ifdef ALT\nnamespace n {\n#endif\n#ifdef ALT\n}\n#endif // EDGE\n";
    inspect(paired, "", Edge::Clean);
    inspect(&paired.replace("namespace n {", "int f() { return 1;"), "", Edge::Dirty);
    inspect(&paired.replace("#ifdef ALT\n}", "#if ALT\n}"), "", Edge::Dirty);
    inspect(
        &format!(
            "namespace outer {{\n{}#ifndef ALT\n}}\n#endif\n",
            paired.replace("}\n#", "}}\n#")
        ),
        "",
        Edge::Dirty,
    );
    inspect(
        "namespace outer {\n#ifdef OTHER\nnamespace n {\n#elif defined(ALT)\n}\n#endif // EDGE\n#ifndef ALT\n}\n#endif\n",
        "",
        Edge::Dirty,
    );
}

#[test]
fn wp5350_inherited_boundary_reaches_the_next_chain() {
    // The impossible arm cannot execute. Its end inherits a proof from
    // FIRST (which ends in an unprovable skipped function-try-block), and
    // that receipt is needed again at the next directive.
    let first = "#ifdef FIRST\nint f() try { return 1; } catch (...) { return 2; }\n#else\nint f() { return 0; }\n#endif\n";
    let impossible =
        "#ifdef MISSING\n#include \"wp5350-no-such-header.h\"\n#else\nint g();\n#endif\n";
    inspect(&format!("{first}{impossible}#ifdef ALT // EDGE\n#endif\n"), "", Edge::Inherited);
    // A matched closer with a dirty all-arms entry preserves no live
    // boundary. Even a known prior receipt cannot clean up that state.
    let pair = "#ifdef ALT\n#define BEGIN extern \"C\" {\n#define END }\n#else\n#define BEGIN\n#define END\n#endif\n";
    inspect(
        &format!("{pair}BEGIN\n{first}END\n{}", impossible.replace("#else", "#else // EDGE")),
        "",
        Edge::NoReceipt,
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ExpectedEdge {
    Clean,
    DirtyNoA6,
    A6Arms(Vec<&'static str>),
    A6HasSkippedInclude,
}

#[allow(clippy::too_many_lines)]
fn inspect_with_opts(
    source: &str,
    extra_files: &[(&str, &str)],
    extra_args: &[&str],
    scope: PpRecordScope,
    expected: &ExpectedEdge,
) {
    let dir = std::env::temp_dir().join(format!(
        "kiln-braces-5394-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("unit.cpp");
    std::fs::write(&path, source).unwrap();
    for &(rel, content) in extra_files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, content).unwrap();
    }
    for level in [19, 22] {
        let mut args: Vec<String> =
            vec!["-std=c++20".into(), format!("-fclang-compat={level}"), "-fsyntax-only".into()];
        for &arg in extra_args {
            args.push(arg.replace("$DIR", &dir.to_string_lossy()));
        }
        args.push(path.to_string_lossy().into_owned());
        let opts = FrontEndOptions {
            pp_record: true,
            pp_record_scope: scope,
            pp_record_resolve_skipped: true,
            decl_extents: true,
            ..FrontEndOptions::default()
        };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let (ast, sm, pp) = (fe.ast, fe.sm, fe.pp.record().unwrap());
            let index = ast
                .placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
                .unwrap();
            let cs = ConfigScopeIndex::build(ast, sm, pp, index, false, false);
            let ix = pp
                .conds()
                .iter()
                .position(|row| {
                    let (id, off) = sm.offset_of(row.hash).unwrap();
                    sm.text(id)[off as usize..].lines().next().unwrap().ends_with("// EDGE")
                })
                .map(CondIx::from_index)
                .unwrap();
            let (base, _) = sm.entry_bounds(pp.cond(ix).hash).unwrap();
            let scan = &cs.instances[&base];
            let clean = scan.cond_boundary[&ix];
            let deps = scan.cond_boundary_a6.get(&ix);
            match expected {
                ExpectedEdge::Clean => {
                    assert!(
                        clean,
                        "compat={level} expected Clean, got dirty (deps={deps:?}):\n{source}"
                    );
                }
                ExpectedEdge::DirtyNoA6 => {
                    assert!(!clean, "compat={level} expected DirtyNoA6, got clean:\n{source}");
                    assert_eq!(
                        deps, None,
                        "compat={level} expected no A6 boundary receipt, got {deps:?}:\n{source}"
                    );
                }
                ExpectedEdge::A6Arms(want_arms) => {
                    assert!(
                        !clean,
                        "compat={level} expected A6-only edge, got unconditional clean:\n{source}"
                    );
                    let Some(A6Deps::Known(set)) = deps else {
                        panic!("compat={level} expected A6Deps::Known, got {deps:?}:\n{source}");
                    };
                    let got: Vec<&str> = set
                        .iter()
                        .filter_map(|t| match t {
                            WaivedArmTarget::ConditionalArm { condition_text, .. } => {
                                Some(condition_text.as_str())
                            }
                            _ => None,
                        })
                        .collect();
                    for &want in want_arms {
                        assert!(
                            got.contains(&want),
                            "compat={level} missing expected arm {want:?} in {set:?}:\n{source}"
                        );
                    }
                    assert_eq!(
                        set.len(),
                        want_arms.len(),
                        "compat={level} unexpected extra targets in {set:?}:\n{source}"
                    );
                }
                ExpectedEdge::A6HasSkippedInclude => {
                    assert!(
                        !clean,
                        "compat={level} expected A6-only edge, got unconditional clean:\n{source}"
                    );
                    let Some(A6Deps::Known(set)) = deps else {
                        panic!("compat={level} expected A6Deps::Known, got {deps:?}:\n{source}");
                    };
                    assert!(
                        set.iter().any(|t| matches!(t, WaivedArmTarget::SkippedInclude { .. })),
                        "compat={level} expected SkippedInclude target in {set:?}:\n{source}"
                    );
                }
            }
        })
        .unwrap();
        assert_eq!((report.errors, report.driver_errors), (0, 0), "{source}");
        assert!(report.value.is_some());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5394_specifier_macro_edge_guards() {
    let base_attr = "#if __has_attribute(used)\n#define ATTR_USED __attribute__((__used__))\n#else\n#define ATTR_USED\n#endif\n";
    let fn_and_probe =
        "ATTR_USED static bool f(int x) { return x > 0; }\n#ifdef PROBE // EDGE\n#endif\n";

    // Positive: proved non-brace specifier/attribute macro -> unconditional Clean.
    inspect_with_opts(
        &format!("{base_attr}{fn_and_probe}"),
        &[],
        &[],
        PpRecordScope::Full,
        &ExpectedEdge::Clean,
    );

    // Guard: `table.all_unstable` (unparseable pragma).
    inspect_with_opts(
        &format!("{base_attr}#ifdef ALT\n#pragma push_macro(1)\n#endif\n{fn_and_probe}"),
        &[],
        &[],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `any_unread_skipped_include` (opaque computed skipped `#include`).
    inspect_with_opts(
        &format!("{base_attr}#ifdef ALT\n#include OPAQUE_HDR\n#endif\n{fn_and_probe}"),
        &[],
        &[],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `entry.non_specifier_def` (brace / semicolon / unbalanced / non-specifier alt).
    for alt in ["{", "}", ";", "(1", "int va"] {
        inspect_with_opts(
            &format!(
                "#ifdef ALT\n#define ATTR_USED {alt}\n#else\n#define ATTR_USED __attribute__((__used__))\n#endif\n{fn_and_probe}"
            ),
            &[],
            &[],
            PpRecordScope::Full,
            &ExpectedEdge::DirtyNoA6,
        );
    }

    // Guard: `!entry.live_user_def` (only defined in skipped arm).
    inspect_with_opts(
        "#ifdef ALT\n#define FOO __attribute__((__used__))\n#endif\nvoid FOO() {}\n#ifdef PROBE // EDGE\n#endif\n",
        &[],
        &[],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `entry.is_open()` (`-D`, `-U`, and tested `#ifndef`).
    inspect_with_opts(
        &format!("#ifdef ALT\n#define ATTR_USED\n#endif\n{fn_and_probe}"),
        &[],
        &["-DATTR_USED=__attribute__((__used__))"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );
    inspect_with_opts(
        &format!("{base_attr}{fn_and_probe}"),
        &[],
        &["-UATTR_USED"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );
    inspect_with_opts(
        &format!(
            "#ifndef ATTR_USED\n#define ATTR_USED __attribute__((__used__))\n#endif\n{fn_and_probe}"
        ),
        &[],
        &[],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `entry.platform_def` (system header defines macro alongside user def).
    inspect_with_opts(
        &format!("#include <sys_attr.h>\n{base_attr}{fn_and_probe}"),
        &[("sys/sys_attr.h", "#ifdef ALT\n#define ATTR_USED ;\n#endif\n")],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `entry.has_undef` (skipped `#undef`).
    inspect_with_opts(
        &format!("{base_attr}#ifdef ALT\n#undef ATTR_USED\n#endif\n{fn_and_probe}"),
        &[],
        &[],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `entry.defined_in_prefix` (skipped `#define` in `-include` prefix file).
    inspect_with_opts(
        &format!("{base_attr}{fn_and_probe}"),
        &[("prefix.h", "#ifdef ALT\n#define ATTR_USED __attribute__((__used__))\n#endif\n")],
        &["-include", "$DIR/prefix.h"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `entry.live_unstable_evidence` (two differing live `#define`s,
    // second non-empty so the macro sits inside the declaration's `[start, through)`).
    inspect_with_opts(
        &format!("#define ATTR_USED\n#define ATTR_USED __attribute__((__used__))\n{fn_and_probe}"),
        &[],
        &["-Wno-macro-redefined"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `table.pragma_pushed_or_popped` (skipped `push_macro`).
    inspect_with_opts(
        &format!(
            "{base_attr}#ifdef ALT\n#pragma push_macro(\"ATTR_USED\")\n#endif\n{fn_and_probe}"
        ),
        &[],
        &[],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `body_refs` must be closed identifiers (nested macro in attribute argument).
    inspect_with_opts(
        &format!(
            "#define INNER __used__\n#if __has_attribute(used)\n#define ATTR_USED __attribute__((INNER))\n#else\n#define ATTR_USED\n#endif\n{fn_and_probe}"
        ),
        &[],
        &[],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5394_a6_numeric_fallback_edge_guards() {
    let sys_lim = "#define MY_PATH_MAX 4096\n";
    let fallback = "#if !defined(MY_PATH_MAX)\n#define MY_PATH_MAX 4096\n#endif\n";
    let close_probe =
        "static char *f(char ret[MY_PATH_MAX]) { return ret; }\n#ifdef PROBE // EDGE\n#endif\n";
    let open_probe =
        "static char *f(char ret[MY_PATH_MAX]) {\n#ifdef PROBE // EDGE\n#endif\nreturn ret;\n}\n";

    // Positive (`a6_closes` and `a6_opens`): charges exact `#if !defined(MY_PATH_MAX)`.
    inspect_with_opts(
        &format!("#include <lim.h>\n{fallback}{close_probe}"),
        &[("sys/lim.h", sys_lim)],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::A6Arms(vec!["#if !defined(MY_PATH_MAX)"]),
    );
    inspect_with_opts(
        &format!("#include <lim.h>\n{fallback}{open_probe}"),
        &[("sys/lim.h", sys_lim)],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::A6Arms(vec!["#if !defined(MY_PATH_MAX)"]),
    );

    // Guard: `unread_inc_a6` is `None` under `PpRecordScope::Structure` and when
    // skipped-header lexing exceeds its depth budget (`any_budget_exceeded`).
    inspect_with_opts(
        &format!("#include <lim.h>\n{fallback}{close_probe}"),
        &[("sys/lim.h", sys_lim)],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Structure,
        &ExpectedEdge::DirtyNoA6,
    );
    let mut deep_headers: Vec<(String, String)> = vec![("sys/lim.h".into(), sys_lim.into())];
    for depth in 0..65 {
        let content =
            if depth < 64 { format!("#include \"d{}.h\"\n", depth + 1) } else { String::new() };
        deep_headers.push((format!("d{depth}.h"), content));
    }
    let deep_refs: Vec<(&str, &str)> =
        deep_headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    inspect_with_opts(
        &format!(
            "#include <lim.h>\n{fallback}#ifdef ALT\n#include \"d0.h\"\n#endif\n{close_probe}"
        ),
        &deep_refs,
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `table.pragma_pushed_or_popped` (skipped `push_macro`).
    inspect_with_opts(
        &format!(
            "#include <lim.h>\n{fallback}#ifdef ALT\n#pragma push_macro(\"MY_PATH_MAX\")\n#endif\n{close_probe}"
        ),
        &[("sys/lim.h", sys_lim)],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `entry.has_undef` (skipped `#undef`).
    inspect_with_opts(
        &format!(
            "#include <lim.h>\n{fallback}#ifdef ALT\n#undef MY_PATH_MAX\n#endif\n{close_probe}"
        ),
        &[("sys/lim.h", sys_lim)],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `entry.defined_in_prefix` (live `#define` in `-include` prefix file).
    inspect_with_opts(
        &format!("{fallback}{close_probe}"),
        &[("prefix.h", sys_lim)],
        &["-include", "$DIR/prefix.h"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `skipped_cache` user header redefining `MY_PATH_MAX` (both plain and brace-bearing).
    for hdr_body in
        ["#define MY_PATH_MAX 4096\n", "#define MY_PATH_MAX {\n", "#define MY_PATH_MAX ;\n"]
    {
        inspect_with_opts(
            &format!(
                "#include <lim.h>\n{fallback}#ifdef ALT\n#include \"redef.h\"\n#endif\n{close_probe}"
            ),
            &[("sys/lim.h", sys_lim), ("redef.h", hdr_body)],
            &["-isystem", "$DIR/sys"],
            PpRecordScope::Full,
            &ExpectedEdge::DirtyNoA6,
        );
    }

    // Guard: live non-guard conditional enclosing `#define` charges its non-live sibling arm.
    inspect_with_opts(
        &format!("#ifdef LIVE_DEF\n#define MY_PATH_MAX 4096\n#endif\n{fallback}{close_probe}"),
        &[],
        &["-DLIVE_DEF"],
        PpRecordScope::Full,
        &ExpectedEdge::A6Arms(vec!["#if !defined(MY_PATH_MAX)", "implicit #else"]),
    );

    // Guard: live-elsewhere conflict on an unread skipped `#include` turns
    // merged `head_a6` into `A6Deps::Conflict`, which must not enter `a6_closes`.
    inspect_with_opts(
        &format!(
            "#include <lim.h>\n#define TAKE_INC 1\n#include \"inc_toggle.h\"\n#undef TAKE_INC\n#include \"inc_toggle.h\"\n{fallback}{close_probe}"
        ),
        &[
            ("sys/lim.h", sys_lim),
            ("empty.h", ""),
            (
                "inc_toggle.h",
                "#ifdef TAKE_INC\n#define HDR_NAME \"empty.h\"\n#include HDR_NAME\n#endif\n",
            ),
        ],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: unread skipped `#include` merges its `SkippedInclude` receipt.
    inspect_with_opts(
        &format!(
            "#include <lim.h>\n{fallback}#ifdef ALT\n#include OPAQUE_HDR\n#endif\n{close_probe}"
        ),
        &[("sys/lim.h", sys_lim)],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::A6HasSkippedInclude,
    );

    // Guard: `-D` and `-U` on `MY_PATH_MAX` refuse.
    inspect_with_opts(
        &format!("{fallback}{close_probe}"),
        &[],
        &["-DMY_PATH_MAX=4096"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );
    inspect_with_opts(
        &format!("#include <lim.h>\n{fallback}{close_probe}"),
        &[("sys/lim.h", sys_lim)],
        &["-UMY_PATH_MAX", "-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: `a6_blocked` refuses when head mixes an A6-waivable macro and an unwaivable macro.
    inspect_with_opts(
        &format!(
            "#include <lim.h>\n{fallback}#ifdef ALT\n#define BAD ;\n#else\n#define BAD\n#endif\nstatic BAD char *f(char ret[MY_PATH_MAX]) {{ return ret; }}\n#ifdef PROBE // EDGE\n#endif\n"
        ),
        &[("sys/lim.h", sys_lim)],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::DirtyNoA6,
    );

    // Guard: multiple A6-waivable macros in one head merge all their arms.
    inspect_with_opts(
        "#include <lim.h>\n#if !defined(LIM_A)\n#define LIM_A 64\n#endif\n#if !defined(LIM_B)\n#define LIM_B 128\n#endif\nstatic void f(char a[LIM_A], char b[LIM_B]) {}\n#ifdef PROBE // EDGE\n#endif\n",
        &[("sys/lim.h", "#define LIM_A 64\n#define LIM_B 128\n")],
        &["-isystem", "$DIR/sys"],
        PpRecordScope::Full,
        &ExpectedEdge::A6Arms(vec!["#if !defined(LIM_A)", "#if !defined(LIM_B)"]),
    );
}
