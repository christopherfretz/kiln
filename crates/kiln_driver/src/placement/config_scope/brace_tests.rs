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
            let cs = ConfigScopeIndex::build(ast, sm, pp, index);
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
    // FIRST, which is needed again at the next directive.
    let first = "#ifdef FIRST\nint f() { return 1; }\n#else\nint f() { return 0; }\n#endif\n";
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

#[test]
fn wp5363_macro_rbrace_edges_live_skipped_and_unstable_head() {
    // Live macro-spelled `}`: clean only when all `n` braces close stable
    // namespace/linkage/export/function bodies.
    for (body, expected) in [
        ("#define END }\nnamespace inner { int x; END\n", Edge::Clean),
        ("#define END }\nvoid f() { int x = 0; END\n", Edge::Clean),
        ("#define END }\nextern \"C\" { int x; END\n", Edge::Clean),
        ("#define END2 } }\nnamespace a { namespace b { int x; END2\n", Edge::Clean),
        ("#define END }\nstruct S { int x; END", Edge::Dirty),
        ("#define END }\nstruct S { void f() {} END", Edge::Dirty),
        ("#define END }\nauto l = [] { return 0; END", Edge::Dirty),
        ("#define END }\nenum E { a END", Edge::Dirty),
        ("#define END2 } }\nstruct S { void f() { int x = 0; END2", Edge::Dirty),
        (
            "#define END }\n#ifndef ALT\n#define HEAD namespace inner {\n#else\n#define HEAD struct S {\n#endif\nHEAD int x; END",
            Edge::Dirty,
        ),
    ] {
        let suffix = if matches!(expected, Edge::Dirty) {
            "\n#ifdef PROBE // EDGE\n#endif\n;\n"
        } else {
            "#ifdef PROBE // EDGE\n#endif\n"
        };
        inspect(&format!("{body}{suffix}"), "", expected);
    }

    // Skipped-arm macro-spelled `}`: clean iff every brace pops a
    // `skipped_scope_close` (namespace or linkage opener), never a struct,
    // lambda, or mixed nested struct.
    for (arm_body, expected) in [
        ("namespace inner { int x; END", Edge::Clean),
        ("extern \"C\" { int x; END", Edge::Clean),
        ("namespace a { namespace b { int x; END2", Edge::Clean),
        ("struct S { int x; END", Edge::Dirty),
        ("struct S { void f() {} END", Edge::Dirty),
        ("auto l = [] { return 0; END", Edge::Dirty),
        ("struct S { void f() { int x = 0; END2", Edge::Dirty),
    ] {
        let src = if matches!(expected, Edge::Dirty) {
            format!(
                "#define END }}\n#define END2 }} }}\n#ifdef ALT\n{arm_body}\n#endif // EDGE\n#ifdef ALT\n;\n#endif\n"
            )
        } else {
            format!(
                "#define END }}\n#define END2 }} }}\n#ifdef ALT\n{arm_body}\n#endif // EDGE\n"
            )
        };
        inspect(&src, "", expected);
    }
}
