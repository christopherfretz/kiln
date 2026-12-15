//! Rule T (§18.14.11): type facts read through declarations and written
//! parts. Every C++ row checks its value against both choices of NARROW.
//! Independently check that each substitution accounted for its reads.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

fn compile(fixture: &str, compat: u8, narrow: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wp5105");
    let target = if fixture == "neon" { "aarch64-linux-gnu" } else { "x86_64-linux-gnu" };
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args([
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
        ])
        .arg(format!("--target={target}"))
        .arg(format!("-fclang-compat={compat}"))
        .arg(format!("-DNARROW={narrow}"))
        .arg(format!("{fixture}.cpp"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{fixture} compat {compat}, NARROW={narrow}:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn check(fixture: &str, compat: u8, narrow: &str, expected: &[String]) {
    let case = format!("{fixture} compat {compat}, NARROW={narrow}");
    let dump = compile(fixture, compat, narrow);
    let mut observed = BTreeMap::new();
    for line in dump.lines() {
        let Some(key) = line.strip_prefix("keys  key=alias:") else { continue };
        if !key.contains(" rows=") {
            continue;
        }
        let (name, _) = key.split_once('@').unwrap();
        if expected.iter().any(|n| n == name) {
            assert!(observed.insert(name, line).is_none(), "{case}: duplicate {line}");
        }
    }
    for name in expected {
        let line = observed.get(name.as_str()).unwrap_or_else(|| panic!("{case}: missing {name}"));
        // R1 charges the identity of the named type behind a pointer or
        // function type even though its representation stays unchanged.
        let complete = match fixture {
            "clean" => !matches!(name.as_str(), "C36" | "C37" | "C38" | "C39"),
            "clean-parts" => true,
            _ => false,
        };
        let suffix = if complete { " unaccounted=0 cert=1" } else { " unaccounted=1 cert=0" };
        assert!(line.ends_with(suffix), "{case}: expected {suffix}, got {line}");
        // P<Q> has a different canonical key in each world. The value
        // changes, but the specialization itself has a complete account.
        if name.starts_with('K') {
            let arg = if narrow == "int" { "long" } else { "int" };
            assert!(line.contains(&format!("<{arg}> rows=")), "{case}: {line}");
        }
    }
}

fn rows(prefix: char, first: u8, last: u8) -> Vec<String> {
    (first..=last).map(|n| format!("{prefix}{n:02}")).collect()
}

#[test]
fn rule_t_matrix() {
    // Match the original finding numbers for the reported forms.
    let reported =
        [39, 49, 14, 33, 40, 41, 42, 43, 44, 45, 46, 12, 13, 15, 16].map(|n| format!("A{n}"));
    let mut clean = rows('C', 1, 39);
    clean.extend(rows('K', 1, 2));
    let groups = [
        ("reported", reported.to_vec()),
        ("further", rows('B', 1, 49)),
        ("layout", rows('L', 1, 18)),
        ("neon", rows('L', 19, 19)),
        ("parts", rows('P', 1, 29)),
        ("order", rows('O', 1, 18)),
        ("clean", clean),
        ("clean-parts", rows('P', 1, 29)),
    ];
    for compat in [19, 22] {
        for narrow in ["int", "long"] {
            for (fixture, expected) in &groups {
                check(fixture, compat, narrow, expected);
            }
        }
    }
}
