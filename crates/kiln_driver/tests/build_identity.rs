//! The build identity (spec/driver.md "Build identity"; WP-5749) and
//! cargo's features: it is a digest of the sources, so a feature that
//! changes what a program means must be named in it.
#![forbid(unsafe_code)]

use std::path::Path;

/// Named in `kiln_driver::version::build_id`: a stored file of a build with
/// the feature is not read by one without it.
const MARKED: [&str; 1] = ["kiln_sema/odr-verify-mutation"];

/// Not named: each leaves the meaning of every program, and so what a
/// stored file holds, as it is (the reasons are in spec/driver.md).
const UNMARKED: [&str; 8] = [
    "kiln_ast/std-intern",
    "kiln_driver/dist",
    "kiln_oven/leaf-check",
    "kiln_oven/op-stats",
    "kiln_oven/split",
    "kiln_pp/pp-profile",
    "kiln_sema/inst-work-counter",
    "kiln_sema/op-stats",
];

/// The names in the `[features]` table of the manifest `text`.
fn features(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .skip_while(|l| *l != "[features]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('=').map(|(name, _)| name.trim().trim_matches('"')))
        .collect()
}

/// Every feature of every crate is in one of the lists: a new one needs a
/// decision.
#[test]
fn every_feature_is_marked_or_harmless() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let mut found = Vec::new();
    for e in std::fs::read_dir(root.join("crates")).unwrap() {
        let dir = e.unwrap().path();
        let name = dir.file_name().unwrap().to_str().unwrap().to_owned();
        let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) else { continue };
        found.extend(features(&text).iter().map(|f| format!("{name}/{f}")));
    }
    let text = std::fs::read_to_string(root.join("xtask/Cargo.toml")).unwrap();
    found.extend(features(&text).iter().map(|f| format!("xtask/{f}")));
    found.sort();
    let mut listed: Vec<&str> = MARKED.iter().chain(&UNMARKED).copied().collect();
    listed.sort_unstable();
    assert_eq!(
        found, listed,
        "decide whether a build with the feature may read the files of a build without it: \
         name it in kiln_driver::version::build_id and MARKED, or add it to UNMARKED and \
         its reason to spec/driver.md \"Build identity\""
    );
}
