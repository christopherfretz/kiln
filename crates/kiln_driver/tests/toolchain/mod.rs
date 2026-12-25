//! What tests do about a toolchain, header set or tool that the host may
//! not have (WP-6065; spec/harness.md "Missing toolchains"): the test
//! prints one line, `skipped: <test>: <reason>`, that cargo's capture does
//! not hide, and under the group's `KILN_REQUIRE_...=1` it fails instead.
//!
//! The tests of `kiln_pp`, `kiln_parse`, `kiln_oven` and `kiln_driver`
//! include this one file (`#[path]`), so it uses only `std`.
#![allow(dead_code, reason = "every test binary uses its own part of this file")]

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, PoisonError};

/// `KILN_REQUIRE_GCC`: GCC 16.1 ([`configured_gcc`]) and the host's libstdc++.
pub const REQUIRE_GCC: &str = "KILN_REQUIRE_GCC";
/// `KILN_REQUIRE_LLVM`: the clang and LLVM tools and libc++.
pub const REQUIRE_LLVM: &str = "KILN_REQUIRE_LLVM";

/// Whether `var` is set to exactly `1` (as `xtask::oracle::require_gcc_from`).
pub fn required(var: &str) -> bool {
    std::env::var(var).is_ok_and(|v| v.trim() == "1")
}

/// Prints `skipped: <test>: <why>`. It writes to the handle: the test
/// harness captures only what the print macros write, so this line is in
/// the log of a test that passes. A test that leaves out several runs for
/// one reason prints it once.
pub fn skipped(test: &str, why: &str) {
    static PRINTED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let line = format!("skipped: {test}: {why}\n");
    let mut printed = PRINTED.lock().unwrap_or_else(PoisonError::into_inner);
    if !printed.contains(&line) {
        let _ = std::io::stderr().write_all(line.as_bytes());
        printed.insert(line);
    }
}

/// `test` cannot run: a failure under `var=1`, a [`skipped`] line without.
#[track_caller]
pub fn missing(var: &str, test: &str, why: &str) {
    assert!(!required(var), "{var}=1 and {test} cannot run: {why}");
    skipped(test, why);
}

/// The GCC the environment gives, and how a message names it: the one
/// `KILN_GCC` names, else `g++-16` on `PATH` (as `xtask::oracle::gcc_from`).
/// It may be of another version, or not run at all.
pub fn configured_gcc() -> (String, String) {
    let named = std::env::var("KILN_GCC").unwrap_or_default();
    match named.trim() {
        "" => ("g++-16".to_owned(), "KILN_GCC is not set and g++-16 on PATH".to_owned()),
        gcc => (gcc.to_owned(), format!("KILN_GCC={gcc}")),
    }
}

/// [`configured_gcc`] when it is GCC 16.1, else [`missing`]. The compiler
/// is asked, not its file name: a wrapper script that runs a 16.1 is one.
#[track_caller]
pub fn gcc16(test: &str) -> Option<String> {
    let (gcc, name) = configured_gcc();
    let why = match Command::new(&gcc).arg("-dumpfullversion").output() {
        Err(e) => format!("does not run ({e})"),
        Ok(o) => {
            let version = String::from_utf8_lossy(&o.stdout).trim().to_owned();
            if o.status.success() && version.starts_with("16.1.") {
                return Some(gcc);
            }
            format!("is another compiler (-dumpfullversion: {version:?}, {})", o.status)
        }
    };
    missing(REQUIRE_GCC, test, &format!("it needs GCC 16.1: {name} {why}"));
    None
}

/// [`gcc16`] and its installation prefix; [`missing`] when there is none.
#[track_caller]
pub fn gcc16_toolchain(test: &str) -> Option<(String, PathBuf)> {
    let gcc = gcc16(test)?;
    let prefix = gcc_toolchain_of(Path::new(&gcc));
    if prefix.is_none() {
        missing(REQUIRE_GCC, test, &format!("no installation prefix from {gcc}"));
    }
    Some((gcc, prefix?))
}

/// Derives `--gcc-toolchain=` from `gcc -print-search-dirs` (matching
/// `xtask::oracle::gcc_toolchain_of`, handling wrapper scripts).
pub fn gcc_toolchain_of(gcc: &Path) -> Option<PathBuf> {
    let o = Command::new(gcc).arg("-print-search-dirs").output().ok()?;
    let out = String::from_utf8_lossy(&o.stdout);
    let inst = out.lines().find_map(|l| l.strip_prefix("install:"))?.trim();
    // `<prefix>/lib/gcc/<triple>/<version>/` -> `<prefix>`.
    let mut p = PathBuf::from(inst);
    for _ in 0..4 {
        p = p.parent()?.to_path_buf();
    }
    std::fs::canonicalize(p).ok().filter(|d| d.is_dir())
}

/// `<meta>` below a GCC 16.1 installation prefix.
pub const GCC16_META: &str = "include/c++/16.1.0/meta";

/// The installation prefix of a GCC 16.1 with the real `<meta>`: that of
/// [`configured_gcc`], else `.toolchain/gcc-16.1.0-image/usr/local` in the
/// checkout or a directory above it. What counts is the header, not the
/// compiler: `KILN_GCC` may name another GCC, or a script. [`missing`] when
/// neither has it.
#[track_caller]
pub fn gcc16_meta(test: &str) -> Option<PathBuf> {
    const IMAGE: &str = ".toolchain/gcc-16.1.0-image/usr/local";
    let (gcc, name) = configured_gcc();
    let named = gcc_toolchain_of(Path::new(&gcc));
    let above = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(IMAGE));
    let found = named.clone().into_iter().chain(above).find(|p| p.join(GCC16_META).is_file());
    if found.is_none() {
        let gcc = match &named {
            None => "gives no installation prefix".to_owned(),
            Some(p) => format!("has none in {}", p.display()),
        };
        let why = format!(
            "it needs GCC 16.1's <meta> (<prefix>/{GCC16_META}): {name} {gcc}, and no {IMAGE} is \
             in or above the checkout"
        );
        missing(REQUIRE_GCC, test, &why);
    }
    found
}

/// The text of `resource/include-paths/<triple>.txt`, clang's search list
/// with libstdc++. The checked-in list has the libstdc++ directories of the
/// machine it was made on, which for `x86_64` had none; then those of the
/// host's newest GCC that has the headers go first, as clang lists them.
pub fn libstdcxx_search_list(resource: &Path, triple: &str) -> Option<String> {
    const ANGLED: &str = "#include <...> search starts here:\n";
    const FIRST_JOB_DIR: &str = "#   -internal-isystem ";
    let list =
        std::fs::read_to_string(resource.join(format!("include-paths/{triple}.txt"))).ok()?;
    if list.contains("/include/c++/") {
        return Some(list);
    }
    // Debian's spelling of the triple: no vendor.
    let debian = triple.replace("-unknown-", "-");
    let newest = std::fs::read_dir(format!("/usr/lib/gcc/{debian}"))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|v| Path::new(&format!("/usr/include/c++/{v}/vector")).is_file())
        .max();
    let Some(v) = newest else { return Some(list) };
    let up = format!("/usr/lib/gcc/{debian}/{v}/../../../../include");
    let dirs = [
        format!("{up}/c++/{v}"),
        format!("{up}/{debian}/c++/{v}"),
        format!("{up}/c++/{v}/backward"),
    ];
    let lines = |prefix: &str| dirs.iter().flat_map(|d| [prefix, d, "\n"]).collect::<String>();
    let list = list.replacen(ANGLED, &format!("{ANGLED}{}", lines(" ")), 1);
    Some(list.replacen(FIRST_JOB_DIR, &format!("{}{FIRST_JOB_DIR}", lines(FIRST_JOB_DIR)), 1))
}
