//! The errors of the programs whose constraints have a parameter mapping
//! that does not substitute ([temp.constr.normal]/1.4, WP-5802): how many
//! and on which lines, at both compat levels. The conformance files
//! (`tests/conformance/temp.constr.normal/mapping-*.cpp`) list the errors
//! that must be there, but not every note, so the harness does not see an
//! error too many: one mapping gives one error, and the enclosing template
//! is not dropped after it. And which form of a module file the module tests
//! read.
#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const TABLE: &str = "tests/mapping_failure_errors.txt";

/// The lines of the `error:` messages for `file` at `level`, in the order
/// printed.
fn error_lines(file: &Path, text: &str, level: &str) -> Vec<String> {
    let std = text.lines().find_map(|l| l.strip_prefix("//@ std: ")).expect("a std directive");
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = Command::new(kiln)
        .args(["-fsyntax-only", "-ferror-limit=0"])
        .arg(format!("-std={std}"))
        .arg(format!("-fclang-compat={level}"))
        .arg(file)
        .output()
        .expect("kiln++ runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<String> = stderr
        .lines()
        .filter_map(|l| l.split_once(": error: ").or_else(|| l.split_once(": fatal error: ")))
        .map(|(at, _)| at.rsplit(':').nth(1).unwrap_or(at).to_owned())
        .collect();
    let code = i32::from(!lines.is_empty());
    assert_eq!(out.status.code(), Some(code), "{} at {level}:\n{stderr}", file.display());
    lines
}

/// Every file at both levels against the table;
/// `KILN_MAPPING_ERRORS_BLESS=1` rewrites it.
#[test]
fn error_count_and_lines() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = here.join("../../tests/conformance/temp.constr.normal");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("the conformance directory")
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            name.starts_with("mapping-") && name.ends_with(".cpp")
        })
        .collect();
    files.sort();
    let mut got = String::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("a conformance file");
        // These need another unit first; the harness compiles them.
        if text.contains("\n//@ pch: ") || text.contains("\n//@ module: ") {
            continue;
        }
        let name = file.file_name().and_then(|n| n.to_str()).expect("a UTF-8 name");
        for level in ["22", "19"] {
            let lines = error_lines(file, &text, level);
            let _ = write!(got, "{name} {level} {}:", lines.len());
            for line in &lines {
                let _ = write!(got, " {line}");
            }
            got.push('\n');
        }
    }
    let table = here.join(TABLE);
    if std::env::var_os("KILN_MAPPING_ERRORS_BLESS").is_some() {
        std::fs::write(&table, &got).expect("the table is written");
        return;
    }
    let want = std::fs::read_to_string(&table).expect("the table");
    let extra: Vec<&str> = got.lines().filter(|l| !want.lines().any(|w| w == *l)).collect();
    let missing: Vec<&str> = want.lines().filter(|l| !got.lines().any(|g| g == *l)).collect();
    assert!(
        extra.is_empty() && missing.is_empty(),
        "not in {TABLE}:\n{}\nonly in {TABLE}:\n{}",
        extra.join("\n"),
        missing.join("\n")
    );
}

/// What the module tests `mapping-failure-{fold,clang19}-module.cpp` read: a
/// replay of the module's source, also with `-fkiln-bmi-image`. Both modules
/// decline the declaration image, so no test holds the answers of an imported
/// image (WP-5850).
#[test]
fn module_tests_replay_the_source() {
    let inputs = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/temp.constr.normal/Inputs");
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mapping_failure_modules");
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    let kiln = |args: &[&str]| {
        let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        let out = Command::new(kiln).current_dir(&dir).args(args).output().expect("kiln++ runs");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(0), "{args:?}:\n{stderr}");
        stderr
    };
    for (file, name, std, level) in [
        ("fold", "mapping_fold", "-std=c++26", "-fclang-compat=22"),
        ("fold", "mapping_fold", "-std=c++26", "-fclang-compat=19"),
        ("clang19", "mapping_clang19", "-std=c++20", "-fclang-compat=19"),
    ] {
        let unit = inputs.join(format!("mapping-failure-{file}.cppm"));
        let unit = unit.to_str().expect("a UTF-8 path");
        let base = [std, level, "-v", "-fkiln-bmi-image"];
        let made =
            kiln(&[&base[..], &["--precompile", "-x", "c++-module", unit, "-o", "m.pcm"]].concat());
        assert!(
            made.contains("(no declaration image: a checked concept-id)"),
            "{file} {level}: an image, or another reason:\n{made}"
        );
        let text = format!(
            "import {name};\nstatic_assert(first == 11);\nstatic_assert(p<Y>(0) == 1 && p<Y2>(0) == 1);\n"
        );
        std::fs::write(dir.join("use.cpp"), text).expect("the importer is written");
        let module = format!("-fmodule-file={name}=m.pcm");
        let read = kiln(&[&base[..], &["-fsyntax-only", &module, "use.cpp"]].concat());
        assert!(!read.contains("from its declaration image"), "{file} {level}:\n{read}");
    }
}
