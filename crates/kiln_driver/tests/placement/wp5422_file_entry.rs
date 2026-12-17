//! WP-5422: whether a compile command entered a file, keyed by the path the
//! command names it by and its `FileContentId`, read from the command's own
//! record (`file_entry_liveness`, spec/ast.md §4.3.1). `Entered` lists the
//! instance keys of `position_liveness`; `NotEntered` needs a record that
//! proves it; everything else is `Unknown` with its reason, never
//! `NotEntered`. A closed world of commands reading one header normally,
//! only through a precompiled prefix, or not at all pins the three answers.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    FileContentId, FileEntryLiveness, FileEntryUnknown as U, InstanceKey, file_entry_liveness,
    position_liveness,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{MemoryResolver, PpOptions, PpRecord, PpRecordScope, Preprocessor, RecordCarry};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

use super::scratch;
use super::wp5412_scope::{COMPATS, file_of, run};

const H: &str = "#ifndef H_H\n#define H_H\nnamespace n {\nvoid f();\n}\n#endif\n";

fn content(text: &str) -> FileContentId {
    FileContentId {
        len: u32::try_from(text.len()).unwrap(),
        hash: kiln_source::hash::content_hash(text.as_bytes()),
    }
}

fn entered(n: usize) -> impl Fn(&FileEntryLiveness) -> bool {
    move |e| matches!(e, FileEntryLiveness::Entered(keys) if keys.len() == n)
}

/// The answer for `(path, text)`, the same through the `FrontEnd` method.
fn entry(fe: &FrontEnd<'_, '_>, path: &str, text: &str) -> FileEntryLiveness {
    let pp = fe.pp.record().unwrap();
    let got = file_entry_liveness(fe.ast, fe.sm, pp, path, content(text));
    assert_eq!(got, fe.file_entry_liveness(path, content(text)), "{path}");
    got
}

/// The instance keys `position_liveness` lists for `file`.
fn liveness_keys(ast: &Ast, sm: &SourceManager, pp: &PpRecord, file: FileId) -> Vec<InstanceKey> {
    let l = position_liveness(ast, sm, pp, file, 0).unwrap();
    assert!(!l.precompiled, "{l:?}");
    l.instances.into_iter().map(|i| i.instance).collect()
}

/// A header the main file includes is `Entered` under each spelling of
/// its path (relative, `./`, absolute, doubled separators), with the keys
/// of `position_liveness`.
#[test]
fn included_header_is_entered_under_each_spelling() {
    for compat in COMPATS {
        let unit = "#include \"h.h\"\nint x;\n";
        run("wp5422-entered", compat, &[], unit, &[("h.h", H)], false, |fe| {
            let file = file_of(fe, "h.h").unwrap();
            let pp = fe.pp.record().unwrap();
            let keys = liveness_keys(fe.ast, fe.sm, pp, file);
            assert_eq!(keys.len(), 1, "{compat}");
            assert!(keys[0].entered);
            let wd = fe.sm.work_dir().dir().unwrap();
            let dir = wd.to_string_lossy().into_owned();
            let leaf = wd.file_name().unwrap().to_string_lossy().into_owned();
            for path in [
                "h.h".to_owned(),
                "./h.h".to_owned(),
                format!("{dir}/h.h"),
                format!("{dir}//./h.h"),
                fe.sm.file_name(file).to_owned(),
            ] {
                assert_eq!(
                    entry(fe, &path, H),
                    FileEntryLiveness::Entered(keys.clone()),
                    "{compat} {path} (buffer {})",
                    fe.sm.file_name(file)
                );
            }
            // The main file is entered once, with an empty path.
            let main = fe.main_file.unwrap();
            let e = entry(fe, "unit.cpp", unit);
            assert_eq!(e, FileEntryLiveness::Entered(liveness_keys(fe.ast, fe.sm, pp, main)));
            // `..` is kept, as clang keeps it: another spelling of the
            // same file through `..` does not match, so it cannot be
            // `Entered`, and the entered `h.h` with the same bytes blocks
            // `NotEntered`.
            let up = format!("{dir}/../{leaf}/h.h");
            assert_eq!(entry(fe, &up, H), FileEntryLiveness::Unknown(U::PathAlias), "{compat}");
        });
    }
}

/// A command that never names the header: `NotEntered`, though the file
/// exists beside the main file.
#[test]
fn unit_without_the_header_is_not_entered() {
    for compat in COMPATS {
        run("wp5422-none", compat, &[], "int x;\n", &[("h.h", H)], false, |fe| {
            assert!(file_of(fe, "h.h").is_none(), "{compat}");
            assert_eq!(entry(fe, "h.h", H), FileEntryLiveness::NotEntered, "{compat}");
            // Any content: no file with that path was entered.
            assert_eq!(entry(fe, "h.h", "other"), FileEntryLiveness::NotEntered, "{compat}");
        });
    }
}

/// The same path with other bytes than the command read: `Unknown`
/// (`ContentMismatch`), never `NotEntered`; the record says nothing about
/// the content the caller holds.
#[test]
fn same_path_other_content_is_unknown() {
    for compat in COMPATS {
        run("wp5422-content", compat, &[], "#include \"h.h\"\n", &[("h.h", H)], false, |fe| {
            let other = format!("{H}// edited\n");
            assert_eq!(
                entry(fe, "h.h", &other),
                FileEntryLiveness::Unknown(U::ContentMismatch),
                "{compat}"
            );
            assert!(entered(1)(&entry(fe, "h.h", H)), "{compat}");
        });
    }
}

/// A unit with a preprocessing error answers `Unknown` for every path,
/// read or not.
#[test]
fn preprocessing_error_is_unknown() {
    for compat in COMPATS {
        for unit in ["#include \"h.h\"\n#error boom\n", "#error boom\n"] {
            run("wp5422-pp-error", compat, &[], unit, &[("h.h", H)], true, |fe| {
                for path in ["h.h", "unit.cpp", "absent.h"] {
                    assert_eq!(
                        entry(fe, path, H),
                        FileEntryLiveness::Unknown(U::PreprocessingError),
                        "{compat} {unit:?} {path}"
                    );
                }
            });
        }
    }
}

/// `-include h.h` enters the header from the predefines buffer: `Entered`,
/// with the key `position_liveness` gives it.
#[test]
fn forced_include_is_entered() {
    for compat in COMPATS {
        run(
            "wp5422-forced",
            compat,
            &["-include", "h.h"],
            "int x;\n",
            &[("h.h", H)],
            false,
            |fe| {
                let file = file_of(fe, "h.h").unwrap();
                let pp = fe.pp.record().unwrap();
                let keys = liveness_keys(fe.ast, fe.sm, pp, file);
                assert_eq!(keys.len(), 1, "{compat}");
                assert_eq!(keys[0].path.len(), 1, "{:?}", keys[0]);
                assert_eq!(entry(fe, "h.h", H), FileEntryLiveness::Entered(keys), "{compat}");
            },
        );
    }
}

/// A header kiln looked up or lexed without entering it is `NotEntered`:
/// a `__has_include` probe and an include in a skipped group (resolved, as
/// the test runs record skipped includes). An include its guard or
/// `#pragma once` skips after an entry adds no instance.
#[test]
fn probes_and_skipped_includes_are_not_entered() {
    const ONCE: &str = "#pragma once\nint once_v;\n";
    const BARE: &str = "int bare_v;\n";
    for compat in COMPATS {
        let probe = "#if __has_include(\"h.h\")\nint has_h;\n#endif\n";
        run("wp5422-probe", compat, &[], probe, &[("h.h", H)], false, |fe| {
            assert_eq!(entry(fe, "h.h", H), FileEntryLiveness::NotEntered, "{compat} probe");
            // The probe leaves an identify-only buffer: no instance, no
            // text, and `position_liveness` lists none for it.
            if let Some(file) = file_of(fe, "h.h") {
                let pp = fe.pp.record().unwrap();
                let l = position_liveness(fe.ast, fe.sm, pp, file, 0).unwrap();
                assert!(l.instances.is_empty() && !l.precompiled, "{compat} {l:?}");
            }
        });
        let skipped = "#if 0\n#include \"h.h\"\n#endif\nint x;\n";
        run("wp5422-skipped", compat, &[], skipped, &[("h.h", H)], false, |fe| {
            let pp = fe.pp.record().unwrap();
            assert_eq!(pp.skipped_inclusions().len(), 1, "{compat}");
            assert_eq!(entry(fe, "h.h", H), FileEntryLiveness::NotEntered, "{compat} skipped");
        });
        let twice = "#include \"h.h\"\n#include \"h.h\"\n#include \"o.h\"\n#include \"o.h\"\n";
        run("wp5422-twice", compat, &[], twice, &[("h.h", H), ("o.h", ONCE)], false, |fe| {
            assert!(entered(1)(&entry(fe, "h.h", H)), "{compat} guard");
            assert!(entered(1)(&entry(fe, "o.h", ONCE)), "{compat} once");
        });
        // An unguarded header entered twice has two keys.
        let bare = "#include \"b.h\"\nnamespace m {\n#include \"b.h\"\n}\n";
        run("wp5422-bare", compat, &[], bare, &[("b.h", BARE)], false, |fe| {
            let file = file_of(fe, "b.h").unwrap();
            let pp = fe.pp.record().unwrap();
            let keys = liveness_keys(fe.ast, fe.sm, pp, file);
            assert_eq!(keys.len(), 2, "{compat}");
            assert_eq!(entry(fe, "b.h", BARE), FileEntryLiveness::Entered(keys), "{compat}");
        });
    }
}

/// Another file the command read that could be the queried one under
/// another name blocks `NotEntered`: the same bytes under another name,
/// whether or not the final component matches. A file in another
/// directory that only shares the final component, with other bytes, is
/// no alias. A `#line` directive naming the file, or a file with the same
/// final component, blocks it too: a line marker has no bytes to compare.
#[test]
fn possible_aliases_and_line_directives_are_unknown() {
    for compat in COMPATS {
        let sub = "#include \"sub/h.h\"\n";
        let files = [("sub/h.h", "int sub_v;\n"), ("h.h", H)];
        run_tree("wp5422-alias", compat, sub, &files, |fe| {
            assert!(entered(1)(&entry(fe, "sub/h.h", "int sub_v;\n")), "{compat}");
            assert_eq!(entry(fe, "h.h", H), FileEntryLiveness::NotEntered, "{compat}");
        });
        // The same final component and the same bytes: a second spelling of
        // the file (a symbolic link, a copy) cannot be told apart.
        let files = [("sub/h.h", H), ("h.h", H)];
        run_tree("wp5422-alias-copy", compat, sub, &files, |fe| {
            assert!(entered(1)(&entry(fe, "sub/h.h", H)), "{compat}");
            assert_eq!(entry(fe, "h.h", H), FileEntryLiveness::Unknown(U::PathAlias), "{compat}");
        });
        let copy = "#include \"copy.h\"\n";
        run("wp5422-copy", compat, &[], copy, &[("h.h", H), ("copy.h", H)], false, |fe| {
            assert!(entered(1)(&entry(fe, "copy.h", H)), "{compat}");
            assert_eq!(entry(fe, "h.h", H), FileEntryLiveness::Unknown(U::PathAlias), "{compat}");
        });
        // Both entered with the same bytes: neither can be told apart from
        // the other by content, so neither is `Entered`.
        let both = "#include \"h.h\"\n#include \"copy.h\"\n";
        run("wp5422-both", compat, &[], both, &[("h.h", H), ("copy.h", H)], false, |fe| {
            for path in ["h.h", "copy.h"] {
                assert_eq!(
                    entry(fe, path, H),
                    FileEntryLiveness::Unknown(U::PathAlias),
                    "{compat} {path}"
                );
            }
        });
        let line = "#line 10 \"h.h\"\nint x;\n";
        run("wp5422-line", compat, &[], line, &[("h.h", H)], false, |fe| {
            assert_eq!(
                entry(fe, "h.h", H),
                FileEntryLiveness::Unknown(U::LineDirective),
                "{compat}"
            );
            assert_eq!(entry(fe, "g.h", H), FileEntryLiveness::NotEntered, "{compat}");
        });
        // A `#line` naming another directory's `h.h` still blocks: its
        // name is relative to whatever wrote the text, and it has no bytes.
        let marker = "#line 10 \"sub/h.h\"\nint x;\n";
        run("wp5422-marker", compat, &[], marker, &[("h.h", H)], false, |fe| {
            assert_eq!(
                entry(fe, "h.h", H),
                FileEntryLiveness::Unknown(U::LineDirective),
                "{compat}"
            );
        });
    }
}

/// Headers in different directories often share a final component
/// (`Utils.h`): `a/Utils.h` read by the unit does not keep `b/Utils.h`,
/// with other bytes, from `NotEntered`; only the same bytes would.
#[test]
fn same_basename_in_another_directory_is_not_entered() {
    const A: &str = "#pragma once\nnamespace a {\nint util();\n}\n";
    const B: &str = "#pragma once\nnamespace b {\nint util();\n}\n";
    for compat in COMPATS {
        let unit = "#include \"a/Utils.h\"\nint x = a::util();\n";
        let files = [("a/Utils.h", A), ("b/Utils.h", B)];
        run_tree("wp5422-utils", compat, unit, &files, |fe| {
            assert!(file_of(fe, "b/Utils.h").is_none(), "{compat}");
            assert!(entered(1)(&entry(fe, "a/Utils.h", A)), "{compat}");
            assert_eq!(entry(fe, "b/Utils.h", B), FileEntryLiveness::NotEntered, "{compat}");
            // The bytes of the entered `a/Utils.h` under the other path:
            // that could be the same file, so no proof.
            assert_eq!(
                entry(fe, "b/Utils.h", A),
                FileEntryLiveness::Unknown(U::PathAlias),
                "{compat}"
            );
        });
    }
}

/// `unit.cpp` beside `files`, whose paths may name subdirectories.
fn run_tree(
    name: &str,
    compat: &str,
    unit: &str,
    files: &[(&str, &str)],
    inspect: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    let dir = scratch::scratch(name);
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(dir.join("unit.cpp"), unit).unwrap();
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some((*dir).clone());
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Full;
    opts.decl_extents = true;
    let argv = ["-std=c++20", compat, "-fsyntax-only", "unit.cpp"].map(str::to_owned);
    let res = run_front_end("kiln++", &argv, opts, inspect).unwrap();
    assert_eq!(res.errors, 0, "{name} {compat}");
    res.value.unwrap();
}

/// `#embed` reads the bytes of a file without entering it: `Unknown`.
#[test]
fn embedded_file_is_unknown() {
    for compat in COMPATS {
        let unit = "const char d[] = {\n#embed \"h.h\"\n};\n";
        run("wp5422-embed", compat, &["-Wno-everything"], unit, &[("h.h", H)], false, |fe| {
            assert_eq!(entry(fe, "h.h", H), FileEntryLiveness::Unknown(U::Embedded), "{compat}");
        });
    }
}

/// Names that identify no file, and a run without a record.
#[test]
fn unstable_names_and_missing_record_are_unknown() {
    for compat in COMPATS {
        run("wp5422-names", compat, &[], "int x;\n", &[], false, |fe| {
            for path in ["", "-", "<built-in>", "<command line>", "/"] {
                assert_eq!(
                    entry(fe, path, H),
                    FileEntryLiveness::Unknown(U::UnstableName),
                    "{compat} {path:?}"
                );
            }
        });
    }
    let dir = scratch::scratch("wp5422-no-record");
    std::fs::write(dir.join("check.cpp"), "#include \"h.h\"\n").unwrap();
    std::fs::write(dir.join("h.h"), H).unwrap();
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some((*dir).clone());
    opts.decl_extents = true;
    let argv = ["-std=c++20", "-fsyntax-only", "check.cpp"].map(str::to_owned);
    let got = run_front_end("kiln++", &argv, opts, |fe| fe.file_entry_liveness("h.h", content(H)))
        .unwrap()
        .value
        .unwrap();
    assert_eq!(got, FileEntryLiveness::Unknown(U::NoRecord));
}

/// How a command of the closed world reads its prefix.
#[derive(Clone, Copy, Debug)]
enum Prefix {
    /// No prefix: the main file is preprocessed from source.
    None,
    /// A precompiled prefix (a PCH snapshot) of the given header, built
    /// with its record carried (`true`) or recording off (`false`).
    Pch(&'static str, bool),
}

/// Runs `main` (named `main_name`) in-process, after restoring a PCH
/// snapshot of the prefix when there is one, as `-include-pch` does, and
/// hands the unit to `inspect`. `h.h` and `pre.h`/`pre2.h` are found by
/// the include resolver.
fn closed_world_unit<T>(
    main_name: &str,
    main: &str,
    prefix: Prefix,
    inspect: impl FnOnce(&Ast, &SourceManager, &PpRecord) -> T,
) -> T {
    let headers = [("h.h", H), ("pre.h", PRE), ("pre2.h", PRE2)];
    let resolver =
        || headers.iter().fold(MemoryResolver::new(), |r, (name, text)| r.with_header(name, text));
    let options = |record: bool| {
        let mut po = PpOptions::new(Std::Cxx20);
        po.pp_record = record;
        po.pp_record_scope = PpRecordScope::Full;
        po
    };
    match prefix {
        Prefix::None => {
            let sm = SourceManager::new();
            let interner = Arc::new(Interner::new());
            let main_f = sm.add_virtual(main_name, main.to_owned()).unwrap();
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let mut pp = Preprocessor::new(&sm, &engine, &interner, options(true));
            pp.set_include_resolver(Box::new(resolver()));
            pp.enter_main_file(main_f);
            parse_and_inspect(main_name, &sm, Arc::clone(&interner), pp, &sink, &engine, inspect)
        }
        Prefix::Pch(header, carried) => {
            let text = headers.iter().find(|(n, _)| *n == header).unwrap().1;
            let sm = SourceManager::new();
            let interner = Arc::new(Interner::new());
            let pre_f = sm.add_virtual(header, text.to_owned()).unwrap();
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let mut pp = Preprocessor::new(&sm, &engine, &interner, options(carried));
            pp.set_include_resolver(Box::new(resolver()));
            pp.enter_main_file(pre_f);
            while !pp.next().is_eof() {}
            pp.end_main_file().unwrap();
            assert_eq!(engine.error_count(), 0, "{header}: {:?}", sink.take());
            let mut w = kiln_snap::Writer::new();
            w.put(&sm);
            w.put(&interner);
            pp.snap_put(&mut w).unwrap();
            pp.snap_put_record(&mut w);
            let bytes = w.into_bytes();

            let mut r = kiln_snap::Reader::new(&bytes);
            let sm2: SourceManager = r.get().unwrap();
            let interner2: Arc<Interner> = r.get().unwrap();
            let sink2 = MemorySink::new();
            let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), sink2.clone());
            let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, options(true));
            pp2.set_include_resolver(Box::new(resolver()));
            pp2.snap_restore(&mut r).unwrap();
            let carry = pp2.snap_restore_record(&mut r).unwrap();
            let want = if carried { RecordCarry::Restored } else { RecordCarry::NotCarried };
            assert_eq!(carry, want, "{main_name}");
            r.finish().unwrap();
            let main_f = sm2.add_virtual(main_name, main.to_owned()).unwrap();
            pp2.enter_next_main_file(main_f).unwrap();
            parse_and_inspect(
                main_name,
                &sm2,
                Arc::clone(&interner2),
                pp2,
                &sink2,
                &engine2,
                inspect,
            )
        }
    }
}

/// Parses the preprocessed unit, checks it has no error and hands it to
/// `inspect`.
fn parse_and_inspect<'sm, 'a, T>(
    name: &str,
    sm: &SourceManager,
    interner: Arc<Interner>,
    pp: Preprocessor<'sm, 'a>,
    sink: &MemorySink,
    engine: &'a DiagEngine<'sm>,
    inspect: impl FnOnce(&Ast, &SourceManager, &PpRecord) -> T,
) -> T {
    let parse_opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
    let (tu, pp) = kiln_parse::parse_preprocessed(
        pp,
        interner,
        engine,
        Target::for_arch(Arch::X86_64),
        &parse_opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0, "{name}: {:?}", sink.take());
    inspect(&tu.ast, sm, pp.record().unwrap())
}

const PRE: &str = "#include \"h.h\"\nint from_pre;\n";
const PRE2: &str = "int from_pre2;\n";

/// The closed world: command A includes `h.h`; command B reads it only
/// through a precompiled prefix built from `pre.h`, which includes it
/// (record carried or not); command C has a precompiled prefix without
/// it; command D never names it. A: `Entered`. B and C: `Unknown`
/// (`Precompiled`), never `NotEntered`, though the prefix's buffers are in
/// B's source manager and not in C's. D: `NotEntered`. A record gap (the
/// prefix's record not carried) blocks `NotEntered` for a file no buffer
/// names, and leaves the main file `Entered`.
#[test]
fn closed_world_entered_precompiled_and_not_entered() {
    let h = content(H);
    let a =
        closed_world_unit("a.cpp", "#include \"h.h\"\nint a;\n", Prefix::None, |ast, sm, pp| {
            let file = sm.file_ids().find(|&f| sm.file_name(f) == "h.h").unwrap();
            let keys = liveness_keys(ast, sm, pp, file);
            assert_eq!(keys.len(), 1);
            assert_eq!(keys[0].path.len(), 1);
            assert!(keys[0].path[0].file.ends_with("a.cpp"), "{:?}", keys[0]);
            let e = file_entry_liveness(ast, sm, pp, "h.h", h);
            assert_eq!(e, FileEntryLiveness::Entered(keys));
            e
        });
    assert!(entered(1)(&a), "{a:?}");

    for carried in [true, false] {
        let b =
            closed_world_unit("b.cpp", "int b;\n", Prefix::Pch("pre.h", carried), |ast, sm, pp| {
                assert!(sm.has_snapshot_prefix());
                let file = sm.file_ids().find(|&f| sm.file_name(f) == "h.h");
                assert!(file.is_some(), "the prefix's buffer is restored");
                assert_eq!(pp.is_complete(), carried, "{:?}", pp.gaps());
                (
                    file_entry_liveness(ast, sm, pp, "h.h", h),
                    file_entry_liveness(ast, sm, pp, "absent.h", h),
                    file_entry_liveness(ast, sm, pp, "b.cpp", content("int b;\n")),
                )
            });
        assert_eq!(b.0, FileEntryLiveness::Unknown(U::Precompiled), "B carried={carried}");
        let absent = if carried { U::Precompiled } else { U::RecordGap };
        assert_eq!(b.1, FileEntryLiveness::Unknown(absent), "B carried={carried}");
        assert!(entered(1)(&b.2), "B carried={carried}: {:?}", b.2);

        let c = closed_world_unit(
            "c.cpp",
            "int c;\n",
            Prefix::Pch("pre2.h", carried),
            |ast, sm, pp| {
                assert!(!sm.file_ids().any(|f| sm.file_name(f) == "h.h"));
                file_entry_liveness(ast, sm, pp, "h.h", h)
            },
        );
        let want = if carried { U::Precompiled } else { U::RecordGap };
        assert_eq!(c, FileEntryLiveness::Unknown(want), "C carried={carried}");
    }

    let d = closed_world_unit("d.cpp", "int d;\n", Prefix::None, |ast, sm, pp| {
        file_entry_liveness(ast, sm, pp, "h.h", h)
    });
    assert_eq!(d, FileEntryLiveness::NotEntered);
}
