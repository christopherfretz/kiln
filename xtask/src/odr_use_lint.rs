//! Lint V3 of the odr-use contract (WP-5133, spec/sema.md §5.2 "Odr-use
//! records (WP-5133)"): `DeclFlags::USED` has one writer,
//! `Sema::mark_used_on` in `crates/kiln_sema/src/odr_uses.rs`, which every
//! mark reaches through `Sema::mark_used_as`, so that every mark is
//! recorded with its location and kind.
//!
//! The scan is textual, over every crate's `src` directory. A line that
//! names `DeclFlags::USED` other than to test it (`has(`, `contains(`,
//! `.bits()`) is a finding outside the writer's file. Code after
//! `#[cfg(test)]` and comments are not scanned.

#![cfg(test)]

use std::path::{Path, PathBuf};

/// The single writer's file.
const WRITER: &str = "crates/kiln_sema/src/odr_uses.rs";

/// One finding per offending line: `path:line: text`.
fn scan(path: &str, src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, line) in src.lines().enumerate() {
        if line.trim_start().starts_with("#[cfg(test)]") {
            break;
        }
        let code = line.find("//").map_or(line, |k| &line[..k]);
        if raw_used(code) {
            out.push(format!("{path}:{}: {}", i + 1, line.trim()));
        }
    }
    out
}

/// Whether `code` names `DeclFlags::USED` other than to test it.
fn raw_used(code: &str) -> bool {
    const NAME: &str = "DeclFlags::USED";
    let mut rest = code;
    while let Some(k) = rest.find(NAME) {
        let before = rest[..k].trim_end_matches("kiln_ast::decl::");
        let after = &rest[k + NAME.len()..];
        // `DeclFlags::USED_...` would be another flag.
        let other = after.starts_with(|c: char| c == '_' || c.is_ascii_alphanumeric());
        let tested = before.ends_with("has(")
            || before.ends_with("contains(")
            || after.starts_with(".bits()");
        if !other && !tested {
            return true;
        }
        rest = after;
    }
    false
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn used_flag_has_a_single_writer() {
    let root = crate::util::repo_root();
    let mut files = Vec::new();
    let Ok(rd) = std::fs::read_dir(root.join("crates")) else { panic!("crates/ readable") };
    let mut crates: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    crates.sort();
    for c in crates {
        rust_files(&c.join("src"), &mut files);
    }
    assert!(files.iter().any(|f| f.ends_with(WRITER)), "the writer {WRITER} exists");
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        if rel == WRITER {
            continue;
        }
        let src = std::fs::read_to_string(f).expect("readable source");
        found.extend(scan(&rel, &src));
    }
    assert!(
        found.is_empty(),
        "`DeclFlags::USED` is set outside its single writer; mark through \
         Sema::mark_used_as with a kind (spec/sema.md §5.2 \"Odr-use records\"):\n{}",
        found.join("\n")
    );
}

#[test]
fn lint_flags_raw_used_writes() {
    let src = "\
fn f() {
    self.ast.decls.set_flags(d, DeclFlags::USED);
    if self.ast.decls.get(d).has(DeclFlags::USED) {}
    h.flags = h.flags.with(DeclFlags::USED);
    if n.has(kiln_ast::decl::DeclFlags::USED) || x & DeclFlags::USED.bits() != 0 {}
    // self.ast.decls.set_flags(d, DeclFlags::USED);
    let f = DeclFlags::IMPLICIT | kiln_ast::decl::DeclFlags::USED;
    if flags.contains(DeclFlags::USED) { set(DeclFlags::USED_LATER); }
}
#[cfg(test)]
fn g() { self.ast.decls.set_flags(d, DeclFlags::USED); }
";
    let found = scan("x.rs", src);
    let lines: Vec<&str> = found.iter().map(|f| f.split(':').nth(1).unwrap_or_default()).collect();
    assert_eq!(lines, ["2", "4", "7"], "{found:#?}");
}
