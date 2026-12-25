//! The build identity (spec/driver.md "Build identity"; WP-5749): what the
//! digest of the sources covers, that no file compiled into kiln or read
//! by it from `resource/` is outside it, and that a cargo feature which changes what a program means
//! is named beside it.
#![forbid(unsafe_code)]

use std::path::{Component, Path, PathBuf};

#[path = "../src/source_digest.rs"]
mod source_digest;

use source_digest::{source_digest, source_files};

/// Named in `kiln_driver::version::build_id`: a stored file of a build with
/// the feature is not read by one without it.
const MARKED: [&str; 2] = ["kiln_sema/held-verify-mutation", "kiln_sema/odr-verify-mutation"];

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

/// Files outside the crates' `src` that only test code includes.
const TEST_ONLY: [&str; 6] = [
    "crates/kiln_driver/pch-snapshot-format.txt",
    "crates/kiln_driver/tests/fixtures/partial_argument_range.hpp",
    "crates/kiln_driver/tests/fixtures/pseudo_dtor_forms.hpp",
    "crates/kiln_driver/tests/gcc_driver_file/mod.rs",
    "crates/kiln_driver/tests/toolchain/mod.rs",
    "crates/kiln_driver/tests/using_declaration_routes/dependent.cpp",
];

/// The paths `include_str!`, `include_bytes!`, `include!` and
/// `#[path = ...]` name in `text`, as written; what is not one string
/// literal is given as the start of its text.
fn included(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for start in ["include_str!(", "include_bytes!(", "include!(", "#[path ="] {
        for (at, _) in text.match_indices(start) {
            let rest = text[at + start.len()..].trim_start();
            let path = rest.strip_prefix('"').and_then(|r| r.split_once('"')).map(|(p, _)| p);
            out.push(path.map_or_else(|| rest.chars().take(24).collect(), str::to_owned));
        }
    }
    out
}

/// A file outside the crates' `src` that is compiled into kiln is in the
/// digest: else a change of it alone would keep the identity. `resource/`
/// is, as a whole ([`every_resource_file_is_in_the_digest`]).
#[test]
fn every_included_file_is_in_the_digest() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path().join("src"))
        .filter(|d| d.is_dir())
        .collect();
    let mut found = Vec::new();
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let file = e.unwrap().path();
            if file.is_dir() {
                dirs.push(file);
                continue;
            }
            if file.extension().is_none_or(|x| x != "rs") {
                continue;
            }
            for path in included(&std::fs::read_to_string(&file).unwrap()) {
                // A generated file: its build script and that script's
                // inputs are in the digest.
                if path.starts_with("concat!(env!(\"OUT_DIR\"") {
                    continue;
                }
                let mut full = PathBuf::new();
                for c in dir.join(&path).components() {
                    if c == Component::ParentDir {
                        full.pop();
                    } else {
                        full.push(c);
                    }
                }
                let shown = full.strip_prefix(root).unwrap_or(&full).display().to_string();
                let mut parts = shown.split('/');
                let in_src = parts.next() == Some("crates")
                    && parts.next().is_some_and(|c| c.starts_with("kiln_"))
                    && parts.next() == Some("src");
                if !in_src && !shown.starts_with("resource/") {
                    found.push(shown);
                }
            }
        }
    }
    found.sort();
    found.dedup();
    assert_eq!(
        found, TEST_ONLY,
        "a file compiled into kiln goes into the digest (`source_files` in \
         src/source_digest.rs), one that only tests include into TEST_ONLY"
    );
}

/// Every file of `resource/` is in the digest: kiln reads it when it runs,
/// and the predefined macros and the builtin headers decide what a program
/// means. A new file, in a new directory too, is in it without a list.
#[test]
fn every_resource_file_is_in_the_digest() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let mut watched = Vec::new();
    let files = source_files(&root.join("crates"), &mut |p| watched.push(p.to_path_buf())).unwrap();
    let mut dirs = vec![PathBuf::from("resource")];
    let mut n = 0;
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(root.join(&dir)).unwrap() {
            let e = e.unwrap();
            let shown = dir.join(e.file_name());
            if e.path().is_dir() {
                dirs.push(shown);
            } else if !e.file_name().to_str().unwrap().starts_with('.') {
                let f = format!("../{}", shown.display());
                assert!(files.contains(&f), "{f}");
                n += 1;
            }
        }
    }
    assert!(n > 100, "{n}");
    for f in [
        "resource/predefines/x86_64-unknown-linux-gnu.c++26.txt",
        "resource/include/stdint.h",
        "resource/include-clang22/arm_sve.h",
        "resource/share/asan_ignorelist.txt",
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
    ] {
        assert!(files.contains(&format!("../{f}")), "{f}");
    }
    // Cargo looks at a directory's files itself.
    assert!(watched.contains(&root.join("crates/../resource")), "{watched:?}");
}

/// What the digest covers, on a made-up workspace.
#[test]
fn covers_the_sources() {
    let root = std::env::temp_dir().join(format!("kiln-source-digest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let write = |f: &str, text: &str| {
        let p = root.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    let digest = |target: &str| source_digest(&root.join("crates"), target, &mut |_| ());
    write("Cargo.lock", "1");
    write("resource/predefines/t.c++26.txt", "#define __cpp_x 1\n");
    write("crates/kiln_a/Cargo.toml", "[package]\n");
    write("crates/kiln_a/src/lib.rs", "a\n");
    write("crates/kiln_a/src/sub/m.rs", "m\n");
    write("crates/kiln_b/Cargo.toml", "[dependencies]\nkiln_a.workspace = true\n");
    write("crates/kiln_b/src/lib.rs", "b\n");
    let first = digest("64 little").unwrap();
    assert!(first.len() == 32 && first.bytes().all(|b| b.is_ascii_hexdigit()), "{first}");
    // Neither a test nor a hidden file is compiled into kiln.
    write("crates/kiln_a/tests/t.rs", "t\n");
    write("crates/kiln_a/src/.lib.rs.swp", "x");
    write("resource/include/._x.h", "x");
    assert_eq!(digest("64 little"), Some(first.clone()));
    // Where the data is, and whether through a link, is not in it.
    #[cfg(unix)]
    {
        std::fs::rename(root.join("resource"), root.join("data")).unwrap();
        std::os::unix::fs::symlink("data", root.join("resource")).unwrap();
        assert_eq!(digest("64 little"), Some(first.clone()));
        std::fs::remove_file(root.join("resource")).unwrap();
        std::fs::rename(root.join("data"), root.join("resource")).unwrap();
    }
    let mut seen = vec![first.clone()];
    let mut changed = |what: &str, d: Option<String>| {
        let d = d.expect(what);
        assert!(!seen.contains(&d), "{what}");
        seen.push(d);
    };
    changed("pointer width", digest("32 little"));
    changed("byte order", digest("64 big"));
    for (f, text) in [
        ("crates/kiln_a/src/sub/m.rs", "n\n"),
        ("crates/kiln_a/src/sub/m.rs", "n\r\n"),
        ("crates/kiln_a/src/new.rs", ""),
        ("crates/kiln_a/build.rs", "fn main() {}\n"),
        ("crates/kiln_b/Cargo.toml", "[dependencies]\nkiln_a.workspace = true\n\n"),
        ("Cargo.lock", "2"),
        ("Cargo.toml", "[workspace]\n"),
        ("Cargo.toml", "[workspace]\n\n"),
        ("rust-toolchain.toml", "[toolchain]\n"),
        ("rust-toolchain.toml", "[toolchain]\n\n"),
        ("resource/predefines/t.c++26.txt", "#define __cpp_x 2\n"),
        ("resource/predefines/t.c++26.txt", "#define __cpp_x 2\r\n"),
        ("resource/include/stdint.h", "\n"),
        ("resource/include/stdint.h", "\n\n"),
        ("resource/new/dir/f", ""),
    ] {
        write(f, text);
        changed(f, digest("64 little"));
    }
    // Kiln's data or a kiln crate that is not there: no digest, not a
    // partial one.
    std::fs::rename(root.join("resource/predefines"), root.join("p")).unwrap();
    assert_eq!(digest("64 little"), None);
    std::fs::rename(root.join("p"), root.join("resource/predefines")).unwrap();
    assert!(digest("64 little").is_some());
    std::fs::rename(root.join("crates/kiln_a"), root.join("kiln_a")).unwrap();
    assert_eq!(digest("64 little"), None);
    write("crates/kiln_b/Cargo.toml", "[dependencies.kiln_a]\nversion = \"1\"\n");
    assert_eq!(digest("64 little"), None);
    std::fs::remove_dir_all(&root).unwrap();
}
