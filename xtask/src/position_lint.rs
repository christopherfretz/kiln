//! Rule C-lint (spec/ast.md §4.3.3, WP-3994): pins the exact list of
//! `#[expect(clippy::disallowed_methods, reason = "position: ...")]` sites
//! across `kiln_sema`, `kiln_oven`, and `kiln_codegen`, and verifies each
//! crate's `clippy.toml` disallows `SourceManager`'s coordinate decoders.
//!
//! Any semantic read of source coordinates must flow through
//! `Sema::pos_read_presumed` / `Sema::note_pos_read`. Adding a new
//! `#[expect(clippy::disallowed_methods, ...)]` shows up as a visible diff in
//! `xtask/position-disallowed-expects.txt` for review.

#![cfg(test)]

use std::path::{Path, PathBuf};

const CRATES: &[&str] =
    &["crates/kiln_ast", "crates/kiln_sema", "crates/kiln_oven", "crates/kiln_codegen"];
const DISALLOWED_METHODS: &[&str] = &[
    "kiln_source::SourceManager::presumed_line_col",
    "kiln_source::SourceManager::line_col",
    "kiln_source::SourceManager::presumed_file_name",
    "kiln_source::SourceManager::file_name",
    "kiln_source::SourceManager::include_loc",
];
const PINNED_FILE: &str = "xtask/position-disallowed-expects.txt";

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// Scans `src` for `#[expect(...clippy::disallowed_methods...)]` attributes and
/// forbids `#[allow(...clippy::disallowed_methods...)]` bypasses.
fn scan_file(rel: &str, src: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut found = Vec::new();
    let mut violations = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'#' && (bytes.get(i + 1) == Some(&b'[') || bytes.get(i + 1) == Some(&b'!'))
        {
            let start = i;
            let mut j = i + 1;
            if bytes.get(j) == Some(&b'!') {
                j += 1;
            }
            if bytes.get(j) != Some(&b'[') {
                i += 1;
                continue;
            }
            let mut depth = 0i32;
            let mut in_str = false;
            let mut esc = false;
            while j < bytes.len() {
                let b = bytes[j];
                if in_str {
                    if esc {
                        esc = false;
                    } else if b == b'\\' {
                        esc = true;
                    } else if b == b'"' {
                        in_str = false;
                    }
                } else {
                    match b {
                        b'"' => in_str = true,
                        b'[' => depth += 1,
                        b']' => {
                            depth -= 1;
                            if depth == 0 {
                                j += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                j += 1;
            }
            let attr = &src[start..j];
            if attr.contains("clippy::disallowed_methods") {
                if attr.starts_with("#[allow(") || attr.starts_with("#![allow(") {
                    violations.push(format!(
                        "{rel}: forbidden `allow(clippy::disallowed_methods)`; use `#[expect(clippy::disallowed_methods, reason = \"position: ...\")]`"
                    ));
                } else if let Some(reason) = extract_reason(attr) {
                    if !reason.starts_with("position: ") {
                        violations.push(format!(
                            "{rel}: `expect(clippy::disallowed_methods)` reason must start with `\"position: \"` (got `{reason}`)"
                        ));
                    }
                    found.push((rel.to_owned(), reason));
                } else {
                    violations.push(format!(
                        "{rel}: `expect(clippy::disallowed_methods)` must carry `reason = \"position: ...\"`"
                    ));
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    (found, violations)
}

fn extract_reason(attr: &str) -> Option<String> {
    let idx = attr.find("reason")?;
    let rest = &attr[idx + "reason".len()..];
    let eq = rest.find('=')?;
    let after_eq = rest[eq + 1..].trim_start();
    let quoted = after_eq.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                if let Some(esc) = chars.next() {
                    out.push(esc);
                }
            }
            other => out.push(other),
        }
    }
    None
}

fn load_pinned(path: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(path).expect("readable pinned list");
    let mut out = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (file, reason) = trimmed.split_once('\t').unwrap_or_else(|| {
            panic!("{}:{}: expected `<path>\\t<reason>`", path.display(), lineno + 1)
        });
        out.push((file.to_owned(), reason.to_owned()));
    }
    out.sort();
    out
}

#[test]
fn position_clippy_tomls_disallow_coordinate_decoders() {
    let root = crate::util::repo_root();
    for crate_dir in CRATES {
        let toml_path = root.join(crate_dir).join("clippy.toml");
        let text = std::fs::read_to_string(&toml_path)
            .unwrap_or_else(|e| panic!("missing {}: {e}", toml_path.display()));
        for method in DISALLOWED_METHODS {
            assert!(
                text.contains(method),
                "{} must disallow `{method}` (Rule C-lint)",
                toml_path.display()
            );
        }
    }
}

#[test]
fn position_disallowed_expects_match_pinned_list() {
    let root = crate::util::repo_root();
    let mut files = Vec::new();
    for crate_dir in CRATES {
        rust_files(&root.join(crate_dir).join("src"), &mut files);
    }
    let mut actual = Vec::new();
    let mut violations = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).expect("readable source");
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        let (found, bad) = scan_file(&rel, &src);
        actual.extend(found);
        violations.extend(bad);
    }
    assert!(violations.is_empty(), "Rule C-lint attribute violations:\n{}", violations.join("\n"));
    actual.sort();
    let pinned = load_pinned(&root.join(PINNED_FILE));
    assert_eq!(
        actual, pinned,
        "Rule C-lint mismatch against {PINNED_FILE}: every `#[expect(clippy::disallowed_methods, ...)]` site in kiln_sema/kiln_oven/kiln_codegen must be audited and pinned"
    );
}

#[test]
fn position_lint_catches_allow_and_multiline_expect() {
    let src = r#"
#[expect(
    clippy::disallowed_methods,
    reason = "position: diagnostic text"
)]
fn ok() {}
#[allow(clippy::disallowed_methods)]
fn bypass() {}
"#;
    let (found, violations) = scan_file("x.rs", src);
    assert_eq!(found, vec![("x.rs".to_owned(), "position: diagnostic text".to_owned())]);
    assert_eq!(violations.len(), 1);
    assert!(violations[0].contains("forbidden `allow(clippy::disallowed_methods)`"));
}
