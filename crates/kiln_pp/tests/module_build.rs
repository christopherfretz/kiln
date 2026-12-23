//! WP-5749 (spec/driver.md "Build identity"): a module file is read only
//! by the build of kiln whose identity it holds, and a program that sets
//! no identity is told so.
#![forbid(unsafe_code)]

use std::path::PathBuf;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std};
use kiln_pp::{ModuleOptions, PpOptions, Preprocessor, PrintOptions, bmi, print_preprocessed};
use kiln_source::SourceManager;

/// The diagnostics of `import m;` in a program of identity `reader`, with
/// the module file of `m` a program of identity `writer` wrote.
fn import(writer: &str, reader: &str) -> Vec<String> {
    let capsule = bmi::Capsule {
        version: bmi::KILN_VERSION.to_owned(),
        build: writer.to_owned(),
        module: "m".to_owned(),
        kind: bmi::UnitKind::Interface,
        header_input_digest: None,
        predefines: String::new(),
        fingerprint: Vec::new(),
        imports: Vec::new(),
        files: vec![bmi::CapsuleFile {
            path: "m.cppm".to_owned(),
            disk_path: String::new(),
            text: "export module m;\n".to_owned(),
        }],
        includes: Vec::new(),
        embeds: Vec::new(),
        sections: Vec::new(),
    };
    let pcm = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("kiln_pp-build-{}-{writer}-{reader}.pcm", std::process::id()));
    std::fs::write(&pcm, bmi::write(&capsule)).unwrap();
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("main.cpp", "import m;\n".to_owned()).unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let mut o = PpOptions::new(Std::Cxx26);
    o.modules = Some(ModuleOptions {
        module_files: vec![("m".to_owned(), pcm.clone())],
        build: reader.to_owned(),
        ..ModuleOptions::default()
    });
    let mut pp = Preprocessor::new(&sm, &engine, &interner, o);
    pp.enter_main_file(main);
    let print = PrintOptions { line_markers: false, line_directives: false, ucn_as_utf8: false };
    print_preprocessed(&mut pp, print, &mut String::new());
    drop(pp);
    std::fs::remove_file(&pcm).unwrap();
    let shown = pcm.display().to_string();
    sink.take().iter().map(|d| d.message.replace(&shown, "m.pcm")).collect()
}

#[test]
fn only_the_writing_build_reads_a_module_file() {
    let none: Vec<String> = Vec::new();
    assert_eq!(import("one", "one"), none);
    let other = |writer: &str| {
        [format!(
            "module file 'm.pcm' was written by another build of kiln ({writer}); \
             this is build two: build the module file again"
        )]
    };
    assert_eq!(import("one", "two"), other("one"));
    assert_eq!(import("", "two"), other("unknown"));
    let unset = "module file 'm.pcm' cannot be read: this program has no kiln build identity: \
                 kiln was built without all of its sources ('--version' says 'Build: none'), \
                 or the program does not set kiln_pp::ModuleOptions::build";
    assert_eq!(import("one", ""), [unset]);
    assert_eq!(import("", ""), [unset]);
}
