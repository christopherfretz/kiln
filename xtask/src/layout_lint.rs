//! Sealed layout funnel lint (`R-layout`, spec/ast.md §4.3.3, WP-3994 r7 MED-2).
//!
//! Every semantic layout query in `crates/kiln_sema/src/` MUST flow through
//! `crates/kiln_sema/src/layout.rs` so that `(size, align, field/base offsets)`
//! is folded into the active reader's `layout_digest` on every call (hit or
//! miss). Zero exceptions are allowed outside `crates/kiln_sema/src/layout.rs`.
//!
//! Forbidden patterns outside `crates/kiln_sema/src/layout.rs` (excluding
//! comments and `#[cfg(test)]` modules):
//! - `target::size_align` (direct call to the raw target wrapper)
//! - `ensure_layout(` (other than `query_ensure_layout(` and trait method `fn ensure_layout(`)
//! - `type_size_align(` (other than `query_type_size_align(` / `query_type_size_align_ref(`)
//! - `record_layout(` (other than `query_record_layout_direct(` / `ensure_record_layout(`)
//! - `array_layout(` / `constant_array_layout(` / `kiln_abi::Layouter` / `Layouter::`
//! - `kiln_abi::layout::` (`decl_align`, `decl_max_align`, `compat::*`, imports)
//! - `.layouts.get` (direct reads of `Ast::layouts`, including `get_or_*`)

#![cfg(test)]

use std::path::{Path, PathBuf};

const SEMA_SRC_DIR: &str = "crates/kiln_sema/src";
const LAYOUT_FUNNEL: &str = "crates/kiln_sema/src/layout.rs";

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

/// Strips `//` line comments and `/* ... */` block comments (preserving line
/// count) so comment text never triggers false positives.
fn strip_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut block_depth = 0u32;
    let mut in_str = false;
    let mut esc = false;
    while i < bytes.len() {
        let b = bytes[i];
        if block_depth > 0 {
            if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
                block_depth += 1;
                i += 2;
            } else if b == b'*' && bytes.get(i + 1) == Some(&b'/') {
                block_depth -= 1;
                i += 2;
            } else {
                if b == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            continue;
        }
        if in_str {
            out.push(b as char);
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            block_depth = 1;
            i += 2;
            continue;
        }
        if b == b'"' {
            in_str = true;
        }
        out.push(b as char);
        i += 1;
    }
    out
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// True if `code` contains `needle` as a standalone identifier call (not
/// preceded by an identifier character like `query_` and not a `fn <needle>`
/// trait implementation header).
fn has_standalone_call(code: &str, name: &str) -> bool {
    let bytes = code.as_bytes();
    let pat = format!("{name}(");
    let mut start = 0usize;
    while let Some(rel) = code[start..].find(&pat) {
        let idx = start + rel;
        let preceded_by_ident = idx > 0 && is_ident_byte(bytes[idx - 1]);
        if !preceded_by_ident {
            let before = code[..idx].trim_end();
            let is_fn_def = before.ends_with("fn")
                && (before.len() == 2 || !is_ident_byte(before.as_bytes()[before.len() - 3]));
            if !is_fn_def {
                return true;
            }
        }
        start = idx + pat.len();
    }
    false
}

/// Scans one non-`layout.rs` source file and returns `path:line: reason` for
/// every unauthorized layout bypass.
fn scan_file(rel: &str, src: &str) -> Vec<String> {
    let cleaned = strip_comments(src);
    let mut findings = Vec::new();
    for (idx, line) in cleaned.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[cfg(test)]") {
            break;
        }
        let lineno = idx + 1;
        let mut hit = |what: &str| {
            findings.push(format!("{rel}:{lineno}: forbidden `{what}` outside `{LAYOUT_FUNNEL}`"));
        };
        if line.contains("target::size_align") {
            hit("target::size_align");
        }
        if line.contains("kiln_abi::ensure_layout") || has_standalone_call(line, "ensure_layout") {
            hit("ensure_layout");
        }
        if line.contains("kiln_abi::type_size_align")
            || has_standalone_call(line, "type_size_align")
        {
            hit("type_size_align");
        }
        if line.contains("kiln_abi::record_layout") || has_standalone_call(line, "record_layout") {
            hit("record_layout");
        }
        if line.contains("kiln_abi::array_layout") || has_standalone_call(line, "array_layout") {
            hit("array_layout");
        }
        if line.contains("kiln_abi::constant_array_layout")
            || has_standalone_call(line, "constant_array_layout")
        {
            hit("constant_array_layout");
        }
        if line.contains("kiln_abi::Layouter") || line.contains("Layouter::") {
            hit("Layouter");
        }
        if line.contains("kiln_abi::layout::") {
            hit("kiln_abi::layout::*");
        }
        if line.contains(".layouts.get") {
            hit(".layouts.get");
        }
    }
    findings
}

#[test]
fn layout_queries_in_kiln_sema_flow_through_layout_rs() {
    let root = crate::util::repo_root();
    let mut files = Vec::new();
    rust_files(&root.join(SEMA_SRC_DIR), &mut files);
    assert!(!files.is_empty(), "expected Rust sources under {SEMA_SRC_DIR}");

    let mut findings = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        if rel == LAYOUT_FUNNEL {
            continue;
        }
        let src = std::fs::read_to_string(f).expect("readable kiln_sema source");
        findings.extend(scan_file(&rel, &src));
    }
    assert!(
        findings.is_empty(),
        "R-layout funnel violation: every layout query in `{SEMA_SRC_DIR}` MUST route through \
         `{LAYOUT_FUNNEL}` (spec/ast.md §4.3.3):\n{}",
        findings.join("\n")
    );
}

#[test]
fn layout_lint_catches_unauthorized_calls_outside_layout_rs() {
    // Failing fixture proving every forbidden layout bypass in a non-layout.rs
    // file is caught, while sanctioned `query_*` wrappers, `SemaBridge`'s
    // `fn ensure_layout` header, comments, and `#[cfg(test)]` code are allowed.
    let fixture = r"
// Allowed: comment mentioning target::size_align, ensure_layout(x), .layouts.get(d)
/* Allowed block comment: kiln_abi::record_layout(&ast, d, &abi) */
impl SemaBridge for Bridge<'_, '_, '_> {
    fn ensure_layout(&mut self, record: DeclId) -> Option<&RecordLayout> {
        self.sema.query_ensure_layout(record)
    }
}
fn allowed(s: &mut Sema<'_, '_>, ty: QualType, d: DeclId) {
    let _ = s.query_type_size_align(ty);
    let _ = s.query_type_size_align_ref(ty);
    let _ = s.query_record_layout_direct(d);
    s.ensure_record_layout(ty);
}
fn unauthorized(s: &mut Sema<'_, '_>, ty: QualType, d: DeclId) {
    let _ = crate::target::size_align(&s.ast, ty, &s.abi);
    let _ = kiln_abi::ensure_layout(&mut s.ast, d, &s.abi);
    let _ = ensure_layout(&mut s.ast, d, &s.abi);
    let _ = kiln_abi::type_size_align(&s.ast, ty, &s.abi);
    let _ = kiln_abi::constant_array_layout(&s.ast, ty, 2, 3, &s.abi);
    let _ = kiln_abi::record_layout(&s.ast, d, &s.abi);
    let _ = s.ast.layouts.get(d);
    let _ = kiln_abi::Layouter::new(&s.ast, &s.abi);
    let _ = kiln_abi::layout::decl_align(&s.ast, d, &s.abi, false);
}
#[cfg(test)]
fn ignored_in_unit_tests(ast: &Ast, d: DeclId) {
    let _ = ast.layouts.get(d);
}
";
    let findings = scan_file("crates/kiln_sema/src/rogue_caller.rs", fixture);
    assert_eq!(
        findings.len(),
        9,
        "expected exactly 9 unauthorized layout bypass findings, got:\n{}",
        findings.join("\n")
    );
    assert!(findings[0].contains("target::size_align"), "{findings:#?}");
    assert!(findings[1].contains("ensure_layout"), "{findings:#?}");
    assert!(findings[2].contains("ensure_layout"), "{findings:#?}");
    assert!(findings[3].contains("type_size_align"), "{findings:#?}");
    assert!(findings[4].contains("constant_array_layout"), "{findings:#?}");
    assert!(findings[5].contains("record_layout"), "{findings:#?}");
    assert!(findings[6].contains(".layouts.get"), "{findings:#?}");
    assert!(findings[7].contains("Layouter"), "{findings:#?}");
    assert!(findings[8].contains("kiln_abi::layout::*"), "{findings:#?}");
}
