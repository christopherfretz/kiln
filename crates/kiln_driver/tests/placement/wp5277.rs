use std::path::Path;
use std::process::Command;

use super::{
    FileId, PlacementAssumptions, PpRecordScope, R, Unit, after, before, compile_with_clang,
    scratch, with_front_end,
};

const DEFINITIONS: &str = "#ifdef ALT
#define DECL int y();
#else
#define DECL int z();
#endif
";
const MEMBER: &str = "namespace ns { int x; DECL /*edge*/ }\n";
const MID_DECLARATION: &str = "#ifdef ALT
#define DECL int y(); [[nodiscard]]
#else
#define DECL int z();
#endif
namespace ns { int x; DECL /*edge*/ int following(); }
";
const PROOF: PlacementAssumptions = PlacementAssumptions::R4_CONDITIONAL_LAST_MEMBER;
const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

fn edge(source: &str, invocation: &str) -> usize {
    after(source, invocation) - " /*edge*/".len()
}

fn require_proof(u: &Unit<'_>, file: FileId, at: usize, name: &str) {
    let opening = u.ns("ns");
    for evidence in [u.check_ev(file, at), u.check_in_ev(file, at, opening)] {
        let evidence = evidence.unwrap();
        assert_eq!(evidence.placement.opening, opening);
        assert_eq!(u.name(evidence.placement.prev), Some(name));
        assert!(evidence.placement.next.is_none());
        assert!(evidence.assumptions.contains(PROOF));
        assert!(evidence.assumptions.tags().contains(&"R4-conditional-last-member"));
    }
    assert!(u.check(file, at).is_ok());
    assert!(u.check_in(file, at, opening).is_ok());
}

#[test]
fn wp5277_complete_arms_admit_both_offsets() {
    let dir = scratch::scratch("wp5277-complete");
    let source = format!("{DEFINITIONS}{MEMBER}");
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for (arm, name) in [("-UALT", "z"), ("-DALT", "y")] {
                with_front_end(&dir, compat, &[arm], &source, scope, |u| {
                    require_proof(&u, u.main, edge(&source, "DECL /*edge*/"), name);
                    require_proof(&u, u.main, before(&source, "}"), name);
                });
            }
        }
    }
}

#[test]
fn wp5277_covers_elif_and_a_shared_strict_guard() {
    let dir = scratch::scratch("wp5277-elif");
    let definitions = "#if defined(FIRST)\n#define DECL bool first;\n#elif defined(SECOND)\n#define DECL void second();\n#else\n#define DECL double last;\n#endif\n";
    let source = format!("{definitions}{MEMBER}");
    let header = format!("#ifndef MEMBER_GUARD\n#define MEMBER_GUARD\n{source}#endif\n");
    std::fs::write(dir.join("members.h"), &header).unwrap();
    for compat in COMPATS {
        for (args, name) in [
            (["-DFIRST", "-USECOND"], "first"),
            (["-UFIRST", "-DSECOND"], "second"),
            (["-UFIRST", "-USECOND"], "last"),
        ] {
            with_front_end(&dir, compat, &args, &source, PpRecordScope::Structure, |u| {
                require_proof(&u, u.main, edge(&source, "DECL /*edge*/"), name);
            });
            with_front_end(
                &dir,
                compat,
                &args,
                "#include \"members.h\"\n",
                PpRecordScope::Structure,
                |u| {
                    require_proof(&u, u.file("members.h"), edge(&header, "DECL /*edge*/"), name);
                },
            );
        }
    }
}

fn require_refusal(
    dir: &Path,
    compat: &str,
    flags: &[&str],
    source: &str,
    invocation: &str,
    label: &str,
) {
    with_front_end(dir, compat, flags, source, PpRecordScope::Structure, |u| {
        let at = edge(source, invocation);
        let opening = u.ns("ns");
        let wide = u.at(at);
        let scoped = u.at_in(at, opening);
        for verdict in [wide, scoped] {
            assert!(
                matches!(verdict, Err(R::ConditionalArmChangesScope { .. } | R::UnknownText)),
                "{label} {compat} {verdict:?}"
            );
        }
    });
}

#[test]
fn wp5277_refuses_unproved_definitions() {
    let dir = scratch::scratch("wp5277-definition-refusals");
    let cases = [
        ("undefined", "#ifndef ALT\n#define DECL int z();\n#else\n#endif\n"),
        ("missing else", "#ifndef ALT\n#define DECL int z();\n#endif\n"),
        (
            "undef and redefine",
            "#ifdef ALT\n#define DECL int y();\n#undef DECL\n#define DECL int yy();\n#else\n#define DECL int z();\n#endif\n",
        ),
        (
            "opaque include",
            "#ifdef ALT\n#include HEADER\n#define DECL int y();\n#else\n#define DECL int z();\n#endif\n",
        ),
        (
            "unresolvable include",
            "#ifdef ALT\n#include \"missing.h\"\n#define DECL int y();\n#else\n#define DECL int z();\n#endif\n",
        ),
        (
            "transitive paste",
            "#define JOIN(a,b) a ## b\n#ifdef ALT\n#define DECL int JOIN(y,z)();\n#else\n#define DECL int z();\n#endif\n",
        ),
        (
            "macro declarator in the skipped arm",
            "#define y renamed\n#ifdef ALT\n#define DECL int y();\n#else\n#define DECL int z();\n#endif\n",
        ),
    ];
    for compat in COMPATS {
        for (label, definitions) in cases {
            let source = format!("{definitions}{MEMBER}");
            let flags = ["-UALT", "-fkiln-pp-record-resolve-skipped"];
            require_refusal(&dir, compat, &flags, &source, "DECL /*edge*/", label);
        }
        let source = format!("{DEFINITIONS}{MEMBER}");
        for alt in ["-UALT", "-DALT"] {
            let flags = [alt, "-DDECL=int from_flag();"];
            require_refusal(&dir, compat, &flags, &source, "DECL /*edge*/", "open -DDECL");
        }
    }
}

#[test]
fn wp5277_requires_an_independent_complete_member() {
    let dir = scratch::scratch("wp5277-use-refusals");
    for compat in COMPATS {
        for (body, invocation, label) in [
            ("namespace ns { int x; extern DECL /*edge*/ }", "DECL /*edge*/", "member tail"),
            ("namespace ns { int x; DECL DECL /*edge*/ }", "DECL /*edge*/", "uncertified prefix"),
            (
                "#define WRAP(x) x\nnamespace ns { int x; WRAP(DECL) /*edge*/ }",
                "WRAP(DECL) /*edge*/",
                "nested expansion",
            ),
        ] {
            let source = format!("{DEFINITIONS}{body}\n");
            require_refusal(&dir, compat, &["-UALT"], &source, invocation, label);
        }

        require_refusal(
            &dir,
            compat,
            &["-UALT"],
            MID_DECLARATION,
            "DECL /*edge*/",
            "attribute tail",
        );
        let elif = MID_DECLARATION.replace(
            "#ifdef ALT",
            "#if defined(FIRST)\n#define DECL int first();\n#elif defined(ALT)",
        );
        require_refusal(
            &dir,
            compat,
            &["-UFIRST", "-UALT"],
            &elif,
            "DECL /*edge*/",
            "incomplete elif",
        );
        with_front_end(&dir, compat, &["-DALT"], MID_DECLARATION, PpRecordScope::Structure, |u| {
            let at = edge(MID_DECLARATION, "DECL /*edge*/");
            assert_eq!(u.at(at), Err(R::NotMemberBoundary));
            assert!(u.at(before(MID_DECLARATION, "}")).is_ok());
        });

        let prefix = "#ifdef ALT\n#define HEAD inline\n#else\n#define HEAD\n#endif\nnamespace ns { HEAD namespace nested { int y; /*paste*/ } }";
        with_front_end(&dir, compat, &["-UALT"], prefix, PpRecordScope::Structure, |u| {
            let at = before(prefix, "/*paste*/");
            assert!(matches!(u.at(at), Err(R::ConditionalArmChangesScope { .. })));
            assert!(matches!(u.at_in(at, u.ns("ns")), Err(R::ConditionalArmChangesScope { .. })));
        });
    }
}

#[test]
fn wp5277_native_arms_confirm_the_boundary() {
    let dir = scratch::scratch("wp5277-native");
    let positive = format!("{DEFINITIONS}{MEMBER}");
    let pasted = |source: &str| source.replace(" /*edge*/", "\nint m;\n");
    let clangs: Vec<_> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|clang| Command::new(clang).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");
    for clang in clangs {
        for arm in ["-UALT", "-DALT"] {
            let flags = [arm, "-Werror=ignored-attributes"];
            compile_with_clang(clang, &dir, &pasted(&positive), &flags);
            compile_with_clang(clang, &dir, MID_DECLARATION, &flags);
        }
        compile_with_clang(
            clang,
            &dir,
            &pasted(MID_DECLARATION),
            &["-UALT", "-Werror=ignored-attributes"],
        );
        let path = dir.join("edited.cpp");
        std::fs::write(&path, pasted(MID_DECLARATION)).unwrap();
        let output = Command::new(clang)
            .args(["-std=c++20", "-fsyntax-only", "-DALT", "-Werror=ignored-attributes"])
            .arg(path)
            .output()
            .unwrap();
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && message.contains("'nodiscard' attribute"), "{message}");
    }
}
