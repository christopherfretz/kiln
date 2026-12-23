//! Attributes of the earlier declarations of a class or variable template
//! on a specialization formed from a module's declaration image
//! (spec/sema-templates.md "Attributes of a specialization", WP-5800;
//! [dcl.align]/6, GNU `aligned`). The importer is a conformance test; the
//! conformance runner compiles the interface together with it, here the
//! image is read, or the module replayed. The reader completes the
//! specializations before the alignment operands are in
//! (`bmi_image/alignfix.rs`).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn corpus(file: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/conformance/dcl.attr.grammar/");
    format!("{dir}{file}")
}

/// Runs kiln++ in `dir`; asserts success; returns stderr.
fn ok(dir: &Path, args: &[&str]) -> String {
    let o = Command::new(kilnpp())
        .args(["-std=c++20", "-v"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    assert_eq!(o.status.code(), Some(0), "kiln++ {args:?}:\n{stderr}");
    stderr
}

#[test]
fn specializations_have_the_earlier_declarations_attributes() {
    let d = scratch("redecl_attrs");
    let interface = corpus("Inputs/template-redecl-held.cppm");
    let user = corpus("template-redecl-class-held-module.cpp");
    let file = "-fmodule-file=template_redecl_held=m.pcm";
    for target in ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-unknown-linux-gnu"] {
        let v = ok(&d, &[target, "-fkiln-bmi-image", "--precompile", &interface, "-o", "m.pcm"]);
        assert!(v.contains("with a declaration image of "), "{v}");
        let v = ok(&d, &[target, "-fkiln-bmi-image", file, "-fsyntax-only", &user]);
        let note = "note: imported 'template_redecl_held' from its declaration image";
        assert!(v.lines().any(|l| l == note), "{v}");
        ok(&d, &[target, "-fno-kiln-bmi-image", file, "-fsyntax-only", &user]);
    }
}
