//! Rule T (spec/ast.md §18.14.11). The consumer's alias keys must still see
//! the producer's unproved declaration facts after a PCH or module import.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

const SOURCE: &str =
    include_str!("../../../tests/conformance/written_refs/type-fixing-declarations.cpp");

const READERS: &[&str] = &[
    "Size",
    "Align",
    "MemberSize",
    "PatternSize",
    "AliasSize",
    "ImportedSize",
    "Promotion",
    "Underlying",
    "Deduced",
    "Block",
    "LaterSize",
    "Attribute",
    "DefaultArg",
    "Nsdmi",
    "Variable",
    "Enumerator",
];
const CONTROLS: &[&str] = &["Clean", "Wrapped", "ColdBody", "WarmBody"];

fn check_keys(dump: &str, charged: bool, context: &str) {
    for &name in READERS.iter().chain(CONTROLS) {
        let prefix = format!("keys  key=alias:{name}@");
        let mut rows = dump.lines().filter(|l| l.starts_with(&prefix) && l.contains(" cert="));
        let row = rows.next().unwrap_or_else(|| panic!("{context}: missing {name}:\n{dump}"));
        assert!(rows.next().is_none(), "{context}: duplicate {name}:\n{dump}");
        let expected = if charged && READERS.contains(&name) {
            " unaccounted=1 cert=0"
        } else {
            " unaccounted=0 cert=1"
        };
        assert!(row.ends_with(expected), "{context}: expected {expected} in {row}");
    }
}

#[test]
fn type_facts_through_headers_snapshots_and_modules() {
    let (producer, consumer) = SOURCE.split_once("// Consumer starts here.\n").unwrap();
    let clean = producer.replace("noexcept(Guard<long>())", "sizeof(long) == sizeof(NARROW)");
    assert_ne!(clean, producer);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for world in ["-DNARROW=int", "-DNARROW=long"] {
            for (decls, charged) in [(producer, true), (clean.as_str(), false)] {
                let dir = scratch("carry-type-facts");
                let context = format!("{compat} {world} charged={charged}");
                let run = |args: &[&str]| {
                    let out = Command::new(
                        Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"),
                    )
                    .current_dir(&dir)
                    .env("KILN_VERIFY_WRITTEN_REFS", "1")
                    .args([
                        "-std=c++20",
                        compat,
                        world,
                        "-fkiln-decl-extents",
                        "-fkiln-written-ref-keys",
                    ])
                    .args(args)
                    .output()
                    .unwrap();
                    let stderr = String::from_utf8(out.stderr).unwrap();
                    assert!(out.status.success(), "{context} {args:?}:\n{stderr}");
                    (String::from_utf8(out.stdout).unwrap(), stderr)
                };
                let check = |args: &[&str]| {
                    let flags = ["-v", "-fsyntax-only", "-fkiln-dump-written-refs"];
                    let (dump, stderr) = run(&[&flags[..], args].concat());
                    check_keys(&dump, charged, &format!("{context} {args:?}"));
                    stderr
                };
                std::fs::write(dir.join("facts.hpp"), decls).unwrap();
                std::fs::write(dir.join("use.cpp"), consumer).unwrap();
                check(&["-include", "facts.hpp", "use.cpp"]);
                run(&[
                    "-fkiln-pch-snapshot=write",
                    "-x",
                    "c++-header",
                    "facts.hpp",
                    "-o",
                    "facts.pch",
                ]);
                let log =
                    check(&["-fkiln-pch-snapshot=load", "-include-pch", "facts.pch", "use.cpp"]);
                assert!(log.contains("snapshot matches; restoring it"), "{context}: {log}");

                std::fs::write(
                    dir.join("facts.cppm"),
                    format!("export module TypeFacts;\nexport {{\n{decls}\n}}\n"),
                )
                .unwrap();
                std::fs::write(dir.join("import.cpp"), format!("import TypeFacts;\n{consumer}"))
                    .unwrap();
                for (image, flag) in [(false, "-fno-kiln-bmi-image"), (true, "-fkiln-bmi-image")] {
                    run(&[
                        flag,
                        "-fkiln-bmi-kind=2",
                        "--precompile",
                        "facts.cppm",
                        "-o",
                        "facts.pcm",
                    ]);
                    let log = check(&[flag, "-fmodule-file=TypeFacts=facts.pcm", "import.cpp"]);
                    assert_eq!(
                        log.contains("imported 'TypeFacts' from its declaration image"),
                        image,
                        "{context} {flag}: {log}"
                    );
                }
            }
        }
    }
}
