//! The digest of the sources kiln is built from (spec/driver.md "Build
//! identity"; WP-5749). `build.rs` compiles this file to record it,
//! and `tests/build_identity.rs` to test it; the crate itself does not.

use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher as _;
use std::path::Path;

/// Files outside the crates' `src` that are compiled into kiln
/// (`include_str!`), relative to the workspace root;
/// `tests/build_identity.rs` finds one that is missing here.
pub(crate) const EMBEDDED: [&str; 1] = ["resource/include/stdint.h"];

/// The digest of the sources kiln is built from, 32 hex digits: the
/// manifest, build script and `src` tree of every `kiln_*` crate in
/// `crates`, the workspace's manifest, lock file, toolchain file and
/// [`EMBEDDED`] files, and `target` (the pointer width and byte order of
/// the machine kiln is built for). A path counts relative to the workspace,
/// so a copy of the same sources elsewhere has the same digest, and nothing
/// of the building host, the time or the build directory is in it. `None`
/// when a kiln crate that one of them depends on is not there, or a file
/// cannot be read.
///
/// `watch` gets each file and `src` directory that was read. Cargo runs the
/// script again when one of them changes, which rebuilds this crate anyway:
/// it depends on all the others.
pub(crate) fn source_digest(
    crates: &Path,
    target: &str,
    watch: &mut dyn FnMut(&Path),
) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(crates)
        .ok()?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("kiln_") && crates.join(n).join("src").is_dir())
        .collect();
    names.sort();
    let mut files = Vec::new();
    for name in &names {
        let toml = std::fs::read_to_string(crates.join(name).join("Cargo.toml")).ok()?;
        // `kiln_pp.workspace = true`, or `[dependencies.kiln_pp]` in a
        // manifest `cargo vendor` wrote.
        let mut deps = toml.lines().filter_map(|l| {
            let l = l.strip_prefix("[dependencies.").unwrap_or(l);
            let end = l.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')?;
            l.starts_with("kiln_").then(|| &l[..end])
        });
        if deps.any(|d| !names.iter().any(|n| n == d)) {
            return None;
        }
        watch(&crates.join(name).join("src"));
        files.push(format!("{name}/Cargo.toml"));
        if crates.join(name).join("build.rs").is_file() {
            files.push(format!("{name}/build.rs"));
        }
        list(crates, &format!("{name}/src"), &mut files)?;
    }
    if crates.file_name().is_some_and(|n| n == "crates") {
        let root = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"].iter().chain(&EMBEDDED);
        files.extend(root.map(|f| format!("../{f}")).filter(|f| crates.join(f).is_file()));
    }
    files.sort();
    let mut lanes = [DefaultHasher::new(), DefaultHasher::new()];
    lanes[1].write_u8(1);
    // Lengths as bytes of one order, whatever the host's.
    let mut add = |bytes: &[u8]| {
        for h in &mut lanes {
            h.write(&(bytes.len() as u64).to_le_bytes());
            h.write(bytes);
        }
    };
    add(target.as_bytes());
    for f in &files {
        let path = crates.join(f);
        if !f.contains("/src/") {
            watch(&path);
        }
        add(f.as_bytes());
        add(&std::fs::read(&path).ok()?);
    }
    let [a, b] = lanes.map(|h| h.finish());
    Some(format!("{a:016x}{b:016x}"))
}

/// Adds the files below `crates/dir`, spelled from `crates`; hidden ones
/// (an editor's, macOS's `._*`) are skipped.
fn list(crates: &Path, dir: &str, files: &mut Vec<String>) -> Option<()> {
    for e in std::fs::read_dir(crates.join(dir)).ok()? {
        let e = e.ok()?;
        let name = e.file_name().into_string().ok()?;
        if name.starts_with('.') {
            continue;
        }
        let path = format!("{dir}/{name}");
        if e.path().is_dir() {
            list(crates, &path, files)?;
        } else {
            files.push(path);
        }
    }
    Some(())
}
