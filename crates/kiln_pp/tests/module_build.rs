//! WP-5749 (spec/driver.md "Build identity"): a module file is read only
//! by the build of kiln whose identity it holds, and a program that sets
//! no identity is told so.
#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std};
use kiln_pp::{
    ModuleOptions, PpOptions, Preprocessor, PrintOptions, StdModuleCache, StdModuleFile,
    StdModuleLookup, bmi, print_preprocessed,
};
use kiln_source::SourceManager;

/// The module file of `module`, of text `text`, as a program of identity
/// `build` writes it.
fn capsule(module: &str, build: &str, text: &str) -> bmi::Capsule {
    bmi::Capsule {
        version: bmi::KILN_VERSION.to_owned(),
        build: build.to_owned(),
        module: module.to_owned(),
        kind: bmi::UnitKind::Interface,
        header_input_digest: None,
        predefines: String::new(),
        fingerprint: vec![
            ("std".to_owned(), "-std=c++26".to_owned()),
            (bmi::FINGERPRINT_PREDEFINES.to_owned(), "data".to_owned()),
        ],
        imports: Vec::new(),
        files: vec![bmi::CapsuleFile {
            path: format!("{module}.cppm"),
            disk_path: String::new(),
            text: text.to_owned(),
        }],
        includes: Vec::new(),
        embeds: Vec::new(),
        sections: Vec::new(),
    }
}

/// The diagnostics of `main` in a program with the options `modules`, in
/// the order they are given; `path` is shown as `x.pcm`.
fn messages(main: &str, mut modules: ModuleOptions, path: &Path) -> Vec<String> {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("main.cpp", main.to_owned()).unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let mut o = PpOptions::new(Std::Cxx26);
    modules.fingerprint = capsule("m", "", "").fingerprint;
    o.modules = Some(modules);
    let mut pp = Preprocessor::new(&sm, &engine, &interner, o);
    pp.enter_main_file(main);
    let print = PrintOptions { line_markers: false, line_directives: false, ucn_as_utf8: false };
    print_preprocessed(&mut pp, print, &mut String::new());
    drop(pp);
    let shown = path.display().to_string();
    sink.take().iter().map(|d| d.message.replace(&shown, "x.pcm")).collect()
}

/// The diagnostics of `import m;` in a program of identity `reader`, with
/// the module file of `m` a program of identity `writer` wrote.
fn import(writer: &str, reader: &str) -> Vec<String> {
    let pcm = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("kiln_pp-build-{}-{writer}-{reader}.pcm", std::process::id()));
    std::fs::write(&pcm, bmi::write(&capsule("m", writer, "export module m;\n"))).unwrap();
    let modules = ModuleOptions {
        module_files: vec![("m".to_owned(), pcm.clone())],
        build: reader.to_owned(),
        ..ModuleOptions::default()
    };
    let out = messages("import m;\n", modules, &pcm);
    std::fs::remove_file(&pcm).unwrap();
    out
}

#[test]
fn only_the_writing_build_reads_a_module_file() {
    let none: Vec<String> = Vec::new();
    assert_eq!(import("one", "one"), none);
    let other = |writer: &str| {
        [format!(
            "module file 'x.pcm' was written by another build of kiln ({writer}); \
             this is build two: build the module file again"
        )]
    };
    assert_eq!(import("one", "two"), other("one"));
    assert_eq!(import("", "two"), other("unknown"));
    let unset = "module file 'x.pcm' cannot be read: this program has no kiln build identity: \
                 kiln was built without all of its sources ('--version' says 'Build: none'), \
                 or the program does not set kiln_pp::ModuleOptions::build";
    assert_eq!(import("one", ""), [unset]);
    assert_eq!(import("", ""), [unset]);
}

/// A `std` cache whose entry is `entry`, and `again` once that was
/// refused; `log` is what it was told.
struct Cache {
    entry: PathBuf,
    again: Option<PathBuf>,
    log: Rc<RefCell<Vec<String>>>,
}

impl StdModuleLookup for Cache {
    fn find(&self, name: &str, _: &Path) -> Option<StdModuleFile> {
        assert_eq!(name, "std");
        Some(StdModuleFile { path: self.entry.clone(), inputs: Vec::new() })
    }

    fn used(&self, name: &str) {
        self.log.borrow_mut().push(format!("used {name}"));
    }

    fn refused(&self, name: &str, source: &Path, why: &str) -> Option<StdModuleFile> {
        assert_eq!(source.file_name().unwrap(), "std.cppm");
        self.log.borrow_mut().push(format!("refused {name}: {why}"));
        self.again.clone().map(|path| StdModuleFile { path, inputs: Vec::new() })
    }
}

/// An entry of the `std` cache that cannot be used, for any reason, is
/// passed over: the cache is told the reason and may give another once,
/// else the module is built from its source; without a diagnostic
/// (spec/modules.md §11.12). The same file named by the user is a fatal
/// error that gives the reason.
#[test]
fn a_cached_std_that_cannot_be_read_is_built_from_its_source() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("kiln_pp-std-cache-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("std.cppm");
    std::fs::write(&source, "export module std;\n#warning source\n").unwrap();
    let pcm = dir.join("entry.pcm");
    let log = Rc::new(RefCell::new(Vec::new()));
    let again = RefCell::new(None);
    let read = |cached: bool| {
        let mut m = ModuleOptions {
            std_dir: Some(dir.clone()),
            build: "one".to_owned(),
            ..ModuleOptions::default()
        };
        if cached {
            log.borrow_mut().clear();
            m.std_cache = Some(StdModuleCache(Rc::new(Cache {
                entry: pcm.clone(),
                again: again.borrow().clone(),
                log: Rc::clone(&log),
            })));
        } else {
            m.module_files = vec![("std".to_owned(), pcm.clone())];
        }
        messages("import std;\n", m, &pcm)
    };
    let entry = || capsule("std", "one", "export module std;\n#warning entry\n");
    let good = bmi::write(&entry());
    std::fs::write(&pcm, &good).unwrap();
    assert_eq!(read(true), ["entry"]);
    assert_eq!(*log.borrow(), ["used std"]);
    assert_eq!(read(false), ["entry"]);
    let other = dir.join("again.pcm");
    std::fs::write(&other, &good).unwrap();

    let edited = |edit: &dyn Fn(&mut bmi::Capsule)| {
        let mut c = entry();
        edit(&mut c);
        Some(bmi::write(&c))
    };
    let bytes = |edit: &dyn Fn(&mut Vec<u8>)| {
        let mut b = good.clone();
        edit(&mut b);
        Some(b)
    };
    let cases: [(Option<Vec<u8>>, &str); 13] = [
        (edited(&|c| c.build = "two".to_owned()), "was written by another build of kiln (two)"),
        (edited(&|c| c.build.clear()), "was written by another build of kiln (unknown)"),
        (edited(&|c| c.version = "0.0.1".to_owned()), "was built by kiln 0.0.1"),
        (
            edited(&|c| c.fingerprint[1].1 = "other".to_owned()),
            "was written by another build of kiln (one, predefined macros other); \
             this is build one, predefined macros data",
        ),
        (edited(&|c| c.fingerprint[0].1 = "-std=c++20".to_owned()), "was built with '-std=c++20'"),
        (edited(&|c| c.module = "m".to_owned()), "holds module 'm', not 'std'"),
        (bytes(&|b| b[8] = 3), "has format version 3, expected 4"),
        (bytes(&|b| b[8] = 99), "has format version 99, expected 4"),
        (bytes(&|b| *b.last_mut().unwrap() ^= 1), "is corrupt"),
        (bytes(&|b| b.truncate(b.len() / 2)), "is corrupt"),
        (bytes(&|b| b.truncate(0)), "is not a kiln module file"),
        (bytes(&|b| b[..4].copy_from_slice(b"CPCH")), "was built by clang"),
        (None, "not found"),
    ];
    for (file, why) in cases {
        match file {
            Some(b) => std::fs::write(&pcm, b).unwrap(),
            None => std::fs::remove_file(&pcm).unwrap(),
        }
        assert_eq!(read(true), ["source"], "{why}");
        let told = log.borrow().clone();
        assert!(told.len() == 1 && told[0].starts_with("refused std: "), "{why}: {told:?}");
        let reason = if pcm.exists() { why } else { "is corrupt: unreadable" };
        assert!(told[0].contains(reason), "{why}: {told:?}");
        // The entry built again is used; one as bad ends in the source.
        *again.borrow_mut() = Some(other.clone());
        assert_eq!(read(true), ["entry"], "{why}");
        assert_eq!(*log.borrow(), [told[0].as_str(), "used std"], "{why}");
        *again.borrow_mut() = Some(pcm.clone());
        assert_eq!(read(true), ["source"], "{why}");
        assert_eq!(*log.borrow(), [told[0].as_str(), &told[0]], "{why}");
        *again.borrow_mut() = None;
        let named = read(false);
        assert!(named[0].contains(why), "{why}: {named:?}");
        assert!(!named.iter().any(|m| m == "source" || m == "entry"), "{why}: {named:?}");
    }
    // Without a source the cache is not asked.
    std::fs::write(&pcm, &good).unwrap();
    std::fs::remove_file(&source).unwrap();
    assert_eq!(read(true), ["module 'std' not found"]);
    assert!(log.borrow().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
