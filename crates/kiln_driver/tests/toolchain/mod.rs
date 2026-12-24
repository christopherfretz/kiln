//! What tests do about a toolchain, header set or tool that the host may
//! not have (WP-6065; spec/harness.md "Missing toolchains"): the test
//! prints one line, `skipped: <test>: <reason>`, that cargo's capture does
//! not hide, and under the group's `KILN_REQUIRE_...=1` it fails instead.
//!
//! The tests of `kiln_pp`, `kiln_parse`, `kiln_oven` and `kiln_driver`
//! include this one file (`#[path]`), so it uses only `std`.
#![allow(dead_code, reason = "every test binary uses its own part of this file")]

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// `KILN_REQUIRE_GCC`: GCC 16.1 (`KILN_GCC`) and the host's libstdc++.
pub const REQUIRE_GCC: &str = "KILN_REQUIRE_GCC";
/// `KILN_REQUIRE_LLVM`: the clang and LLVM tools and libc++.
pub const REQUIRE_LLVM: &str = "KILN_REQUIRE_LLVM";

/// Whether `var` is set to exactly `1` (as `xtask::oracle::require_gcc_from`).
pub fn required(var: &str) -> bool {
    std::env::var(var).is_ok_and(|v| v.trim() == "1")
}

/// Prints `skipped: <test>: <why>`. It writes to the handle: the test
/// harness captures only what the print macros write, so this line is in
/// the log of a test that passes.
pub fn skipped(test: &str, why: &str) {
    let _ = std::io::stderr().write_all(format!("skipped: {test}: {why}\n").as_bytes());
}

/// `test` cannot run: a failure under `var=1`, a [`skipped`] line without.
#[track_caller]
pub fn missing(var: &str, test: &str, why: &str) {
    assert!(!required(var), "{var}=1 and {test} cannot run: {why}");
    skipped(test, why);
}

/// The compiler `KILN_GCC` names; [`missing`] when it is not set.
#[track_caller]
pub fn kiln_gcc(test: &str) -> Option<OsString> {
    let gcc = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty());
    if gcc.is_none() {
        missing(REQUIRE_GCC, test, "KILN_GCC is not set (it names g++ 16.1)");
    }
    gcc
}

/// The compiler `KILN_GCC` names and its installation prefix;
/// [`missing`] when there is none.
#[track_caller]
pub fn kiln_gcc_toolchain(test: &str) -> Option<(OsString, PathBuf)> {
    let gcc = kiln_gcc(test)?;
    let prefix = gcc_toolchain_of(Path::new(&gcc));
    if prefix.is_none() {
        let why = format!("no installation prefix from KILN_GCC={}", gcc.display());
        missing(REQUIRE_GCC, test, &why);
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
/// the compiler `KILN_GCC` names, else `.toolchain/gcc-16.1.0-image/usr/local`
/// in the checkout or a directory above it. What counts is the header, not
/// the compiler: `KILN_GCC` may name another GCC, or a script. [`missing`]
/// when neither has it.
#[track_caller]
pub fn gcc16_meta(test: &str) -> Option<PathBuf> {
    const IMAGE: &str = ".toolchain/gcc-16.1.0-image/usr/local";
    let gcc = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty());
    let named = gcc.as_ref().and_then(|g| gcc_toolchain_of(Path::new(g)));
    let above = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(IMAGE));
    let found = named.clone().into_iter().chain(above).find(|p| p.join(GCC16_META).is_file());
    if found.is_none() {
        let gcc = match (&gcc, &named) {
            (None, _) => "KILN_GCC is not set".to_owned(),
            (Some(g), None) => format!("no installation prefix from KILN_GCC={}", g.display()),
            (Some(g), Some(p)) => format!("KILN_GCC={} has none in {}", g.display(), p.display()),
        };
        let why = format!(
            "it needs GCC 16.1's <meta> (<prefix>/{GCC16_META}): {gcc}, and no {IMAGE} is in or \
             above the checkout"
        );
        missing(REQUIRE_GCC, test, &why);
    }
    found
}

/// The text of `resource/include-paths/<triple>.txt`, clang's search list
/// with libstdc++. The checked-in list has the libstdc++ directories of the
/// machine it was made on, which for x86_64 had none; then those of the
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
    let lines = |prefix: &str| dirs.iter().map(|d| format!("{prefix}{d}\n")).collect::<String>();
    let list = list.replacen(ANGLED, &format!("{ANGLED}{}", lines(" ")), 1);
    Some(list.replacen(FIRST_JOB_DIR, &format!("{}{FIRST_JOB_DIR}", lines(FIRST_JOB_DIR)), 1))
}
