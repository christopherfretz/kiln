//! End-to-end tests for typed physical diagnostic locations across
//! `FrontEndReport::first_error`, `FrontEndReport::diagnostics`, and attached
//! notes at `-fclang-compat=19` and `-fclang-compat=22` (WP-5218).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_diag::{DiagId, Level, SharedBuffer};
use kiln_driver::front_end::{FrontEndOptions, MacroChain, Physical, PhysicalLoc, run_front_end};
use kiln_driver::{Io, SharedWriter, run_as};
use kiln_source::FileId;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kiln-wp5218-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn byte_offset(haystack: &str, needle: &str) -> u32 {
    u32::try_from(
        haystack
            .find(needle)
            .unwrap_or_else(|| panic!("needle {needle:?} not found in:\n{haystack}")),
    )
    .unwrap()
}

fn opts_in(dir: &Path, stderr: Option<SharedWriter>) -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.working_directory = Some(dir.to_path_buf());
    o.own_thread = false;
    o.stderr = stderr;
    o
}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

/// `#line` repro: two errors on different physical lines with identical
/// presumed `same.cpp:77:30`, plus `#line` renaming the presumed file.
#[test]
fn line_directives_produce_distinct_physical_locations_and_preserve_text() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("line-c{compat}"));
        // Column 30 on both lines (29 bytes before the undeclared identifier).
        let src = "\
#line 77 \"same.cpp\"
int first_decl_pad_xxxxxx =  first_missing;
#line 77 \"same.cpp\"
int second_decl_pad_xxxxx =  second_missing;
";
        let main_path = s.write("real_src.cpp", src);
        let main_s = main_path.to_str().unwrap();
        let off1 = byte_offset(src, "first_missing");
        let off2 = byte_offset(src, "second_missing");
        assert_ne!(off1, off2);

        let err_buf = SharedBuffer::new();
        let cl = argv(&[
            "-std=c++20",
            &format!("-fclang-compat={compat}"),
            "-fsyntax-only",
            "-fno-caret-diagnostics",
            main_s,
        ]);
        let report = run_front_end(
            "kiln++",
            &cl,
            opts_in(&s.0, Some(SharedWriter::new(err_buf.clone()))),
            |fe| fe.main_file.unwrap(),
        )
        .unwrap();

        let main_fid: FileId = report.value.unwrap();
        assert_eq!(report.errors, 2, "c{compat}: {:?}", report.diagnostics);

        let errs: Vec<_> = report.diagnostics.iter().filter(|d| d.level == Level::Error).collect();
        assert_eq!(errs.len(), 2, "c{compat}: {errs:#?}");

        // Presumed locations are identical: same.cpp:77:30.
        for e in &errs {
            let loc = e.location.as_ref().expect("presumed location");
            assert_eq!(
                (loc.presumed_file.as_str(), loc.line, loc.column),
                ("same.cpp", 77, 30),
                "c{compat}: {e:?}"
            );
        }

        // Physical locations are distinct and carry the real file, real path, and exact offsets.
        assert_eq!(
            errs[0].physical,
            Physical::Known {
                loc: PhysicalLoc { file: main_fid, path: main_s.to_owned(), offset: off1 },
                macro_chain: None,
            },
            "c{compat}"
        );
        assert_eq!(
            errs[1].physical,
            Physical::Known {
                loc: PhysicalLoc { file: main_fid, path: main_s.to_owned(), offset: off2 },
                macro_chain: None,
            },
            "c{compat}"
        );

        // `first_error` carries both unchanged presumed `at` and typed `physical`.
        let first = report.first_error.as_ref().expect("first_error");
        let at = first.at.as_ref().expect("presumed at");
        assert_eq!((at.file.as_str(), at.line, at.column), ("same.cpp", 77, 30));
        assert_eq!(first.physical, errs[0].physical);

        // Text output remains byte-identical (presumed locations only).
        assert_eq!(
            err_buf.contents(),
            "same.cpp:77:30: error: use of undeclared identifier 'first_missing'\n\
             same.cpp:77:30: error: use of undeclared identifier 'second_missing'\n\
             2 errors generated.\n",
            "c{compat}"
        );
    }
}

/// `#include`'d `.inc` file (with and without `#line` inside `.inc`).
#[test]
fn included_inc_file_with_and_without_line_directive() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("inc-c{compat}"));
        let inc_src = "\
int inc_plain = missing_plain;
#line 10 \"virtual_gen.cpp\"
int inc_renamed = missing_renamed;
";
        let inc_path = s.write("gen/table.inc", inc_src);
        let main_path = s.write("main.cpp", "#include \"gen/table.inc\"\n");
        let off_plain = byte_offset(inc_src, "missing_plain");
        let off_renamed = byte_offset(inc_src, "missing_renamed");

        let cl = argv(&[
            "-std=c++20",
            &format!("-fclang-compat={compat}"),
            "-fsyntax-only",
            main_path.to_str().unwrap(),
        ]);
        let report = run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| {
            fe.sm
                .file_ids()
                .find(|&f| fe.sm.file_name(f).ends_with("table.inc"))
                .expect("table.inc FileId")
        })
        .unwrap();

        let inc_fid = report.value.unwrap();
        let errs: Vec<_> = report.diagnostics.iter().filter(|d| d.level == Level::Error).collect();
        assert_eq!(errs.len(), 2, "c{compat}: {errs:#?}");

        // First error: no `#line`, in table.inc.
        let p0 = errs[0].physical.loc().expect("known loc");
        assert_eq!(p0.file, inc_fid);
        assert!(p0.path.ends_with("gen/table.inc"), "c{compat}: {}", p0.path);
        assert_eq!(p0.offset, off_plain);
        assert_eq!(errs[0].physical.macro_chain(), None);

        // Second error: `#line 10 "virtual_gen.cpp"`, presumed says virtual_gen.cpp,
        // physical STILL names table.inc with real FileId and exact byte offset.
        assert_eq!(errs[1].location.as_ref().unwrap().presumed_file, "virtual_gen.cpp");
        assert_eq!(errs[1].location.as_ref().unwrap().line, 10);
        let p1 = errs[1].physical.loc().expect("known loc");
        assert_eq!(p1.file, inc_fid);
        assert!(p1.path.ends_with("gen/table.inc"), "c{compat}: {}", p1.path);
        assert_eq!(p1.offset, off_renamed);
        assert_eq!(errs[1].physical.macro_chain(), None);
        let _ = inc_path;
    }
}

/// Macro expansions: single-level, nested 2-level (outermost last), and
/// macro argument.
#[test]
fn macro_chains_single_nested_and_argument_outermost_last() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("macro-c{compat}"));
        let src = "\
#define M_SINGLE single_bad
#define M_INNER inner_bad
#define M_OUTER M_INNER
#define M_WRAP(x) (x)
int a = M_SINGLE;
int b = M_OUTER;
int c = M_WRAP(arg_bad);
";
        let main_path = s.write("macros.cpp", src);
        let main_s = main_path.to_str().unwrap();

        let cl =
            argv(&["-std=c++20", &format!("-fclang-compat={compat}"), "-fsyntax-only", main_s]);
        let report =
            run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| fe.main_file.unwrap()).unwrap();
        let fid = report.value.unwrap();

        let errs: Vec<_> = report.diagnostics.iter().filter(|d| d.level == Level::Error).collect();
        assert_eq!(errs.len(), 3, "c{compat}: {errs:#?}");

        // (a) Single-level macro.
        assert_eq!(
            errs[0].physical,
            Physical::Known {
                loc: PhysicalLoc {
                    file: fid,
                    path: main_s.to_owned(),
                    offset: byte_offset(src, "M_SINGLE;"),
                },
                macro_chain: Some(MacroChain {
                    spelling: Some(PhysicalLoc {
                        file: fid,
                        path: main_s.to_owned(),
                        offset: byte_offset(src, "single_bad"),
                    }),
                    expansions: vec![PhysicalLoc {
                        file: fid,
                        path: main_s.to_owned(),
                        offset: byte_offset(src, "M_SINGLE;"),
                    }],
                }),
            },
            "c{compat}"
        );
        // Macro expansion note carries typed physical location of the macro body spelling.
        assert!(!errs[0].notes.is_empty(), "c{compat}: expected macro note");
        assert_eq!(
            errs[0].notes[0].physical,
            Physical::Known {
                loc: PhysicalLoc {
                    file: fid,
                    path: main_s.to_owned(),
                    offset: byte_offset(src, "single_bad"),
                },
                macro_chain: None,
            },
            "c{compat}"
        );

        // (b) Nested 2-level macro: expansions ordered innermost -> outermost (outermost last).
        assert_eq!(
            errs[1].physical,
            Physical::Known {
                loc: PhysicalLoc {
                    file: fid,
                    path: main_s.to_owned(),
                    offset: byte_offset(src, "M_OUTER;"),
                },
                macro_chain: Some(MacroChain {
                    spelling: Some(PhysicalLoc {
                        file: fid,
                        path: main_s.to_owned(),
                        offset: byte_offset(src, "inner_bad"),
                    }),
                    expansions: vec![
                        PhysicalLoc {
                            file: fid,
                            path: main_s.to_owned(),
                            offset: byte_offset(src, "M_INNER\n"),
                        },
                        PhysicalLoc {
                            file: fid,
                            path: main_s.to_owned(),
                            offset: byte_offset(src, "M_OUTER;"),
                        },
                    ],
                }),
            },
            "c{compat}"
        );
        assert_eq!(
            errs[1].physical.macro_chain().unwrap().outermost().unwrap().offset,
            byte_offset(src, "M_OUTER;")
        );

        // (c) Macro argument: primary caret is at `arg_bad`, chain ends at `M_WRAP`.
        let Physical::Known { loc, macro_chain: Some(chain) } = &errs[2].physical else {
            panic!("c{compat}: expected Known with MacroChain, got {:?}", errs[2].physical);
        };
        assert_eq!(loc.offset, byte_offset(src, "arg_bad"));
        assert_eq!(chain.spelling.as_ref().unwrap().offset, byte_offset(src, "arg_bad"));
        assert_eq!(chain.outermost().unwrap().offset, byte_offset(src, "M_WRAP(arg_bad)"));
    }
}

/// `_Pragma` and `##` token pasting inside macros.
#[test]
fn pragma_operator_and_token_pasting_in_macros() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("pragma-paste-c{compat}"));
        let src = "\
#define DO_PRAGMA(x) _Pragma(x)
DO_PRAGMA(\"kiln_unknown_test_pragma\")
#define CAT(a, b) a##b
int x = CAT(undecl_, pasted);
#define BAD_PASTE(a, b) a##b
int y = BAD_PASTE(+, -);
";
        let main_path = s.write("pp_tricky.cpp", src);
        let main_s = main_path.to_str().unwrap();

        let cl = argv(&[
            "-std=c++20",
            &format!("-fclang-compat={compat}"),
            "-Wunknown-pragmas",
            "-fsyntax-only",
            main_s,
        ]);
        let report =
            run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| fe.main_file.unwrap()).unwrap();
        let fid = report.value.unwrap();

        // (a) `_Pragma` inside macro `DO_PRAGMA`: warning at DO_PRAGMA use,
        // spelling is None (scratch buffer), expansions = [_Pragma@def, DO_PRAGMA@use].
        let pragma_warn = report
            .diagnostics
            .iter()
            .find(|d| d.id == Some(DiagId::pp_unknown_pragma))
            .unwrap_or_else(|| {
                panic!("c{compat}: missing pp_unknown_pragma: {:#?}", report.diagnostics)
            });
        let Physical::Known { loc, macro_chain: Some(chain) } = &pragma_warn.physical else {
            panic!("c{compat}: expected Known with MacroChain, got {:?}", pragma_warn.physical);
        };
        assert_eq!(loc.file, fid);
        assert_eq!(loc.path, main_s);
        assert_eq!(loc.offset, byte_offset(src, "DO_PRAGMA(\""));
        assert_eq!(chain.spelling, None);
        assert_eq!(chain.outermost().unwrap().offset, byte_offset(src, "DO_PRAGMA(\""));
        assert_eq!(chain.expansions.first().unwrap().offset, byte_offset(src, "_Pragma(x)"));

        // (b) Valid `##` paste (`CAT(undecl_, pasted)`): undeclared identifier error at CAT use,
        // spelling is None (synthesized in scratch space), outermost expansion is CAT use,
        // and its `<scratch space>` macro note is Physical::Builtin.
        let pasted_err =
            report.diagnostics.iter().find(|d| d.message.contains("undecl_pasted")).unwrap_or_else(
                || panic!("c{compat}: missing pasted error: {:#?}", report.diagnostics),
            );
        let Physical::Known { loc, macro_chain: Some(chain) } = &pasted_err.physical else {
            panic!("c{compat}: expected Known with MacroChain, got {:?}", pasted_err.physical);
        };
        assert_eq!(loc.file, fid);
        assert_eq!(loc.offset, byte_offset(src, "CAT(undecl_"));
        assert_eq!(chain.spelling, None);
        assert_eq!(chain.outermost().unwrap().offset, byte_offset(src, "CAT(undecl_"));
        assert!(
            pasted_err.notes.iter().any(|n| n.physical == Physical::Builtin),
            "c{compat}: expected Builtin physical loc on <scratch space> note: {:#?}",
            pasted_err.notes
        );

        // (c) Invalid `##` paste (`BAD_PASTE(+, -)`): spelling is `##` in BAD_PASTE def,
        // expansion is BAD_PASTE use.
        let bad_paste_err = report
            .diagnostics
            .iter()
            .find(|d| d.id == Some(DiagId::pp_paste_invalid_token))
            .unwrap_or_else(|| {
                panic!("c{compat}: missing pp_paste_invalid_token: {:#?}", report.diagnostics)
            });
        let Physical::Known { loc, macro_chain: Some(chain) } = &bad_paste_err.physical else {
            panic!("c{compat}: expected Known with MacroChain, got {:?}", bad_paste_err.physical);
        };
        assert_eq!(loc.file, fid);
        assert_eq!(loc.offset, byte_offset(src, "BAD_PASTE(+"));
        assert_eq!(chain.spelling.as_ref().unwrap().offset, byte_offset(src, "##b\nint y"));
        assert_eq!(chain.outermost().unwrap().offset, byte_offset(src, "BAD_PASTE(+"));
    }
}

/// Command-line `-D` error -> `Physical::Builtin`, and `-D` macro expanded
/// in user code -> primary `Known` with `spelling: None` + note `Builtin`.
#[test]
fn command_line_define_errors_and_expansions() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("cmdline-c{compat}"));
        let main_path = s.write("empty.cpp", "int ok = 1;\n");
        let main_s = main_path.to_str().unwrap();

        // Direct `-D` syntax error in `<command line>`: Physical::Builtin.
        let cl = argv(&[
            "-std=c++20",
            &format!("-fclang-compat={compat}"),
            "-DF(1)=2",
            "-fsyntax-only",
            main_s,
        ]);
        let report = run_front_end("kiln++", &cl, opts_in(&s.0, None), |_| ()).unwrap();
        assert!(report.errors >= 1, "c{compat}: expected -D error");
        let first = report.first_error.as_ref().expect("first_error");
        assert_eq!(first.physical, Physical::Builtin, "c{compat}: {first:?}");
        assert_eq!(report.diagnostics[0].physical, Physical::Builtin, "c{compat}");

        // `-DBAD=nope` expanded in user code: primary is Known in user file (spelling: None),
        // macro-expansion note pointing into `<command line>` is Builtin.
        let use_src = "int x = BAD;\n";
        let use_path = s.write("use_d.cpp", use_src);
        let use_s = use_path.to_str().unwrap();
        let cl = argv(&[
            "-std=c++20",
            &format!("-fclang-compat={compat}"),
            "-DBAD=nope",
            "-fsyntax-only",
            use_s,
        ]);
        let report =
            run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| fe.main_file.unwrap()).unwrap();
        let fid = report.value.unwrap();
        let err = report.diagnostics.iter().find(|d| d.level == Level::Error).unwrap();
        assert_eq!(
            err.physical,
            Physical::Known {
                loc: PhysicalLoc {
                    file: fid,
                    path: use_s.to_owned(),
                    offset: byte_offset(use_src, "BAD"),
                },
                macro_chain: Some(MacroChain {
                    spelling: None,
                    expansions: vec![PhysicalLoc {
                        file: fid,
                        path: use_s.to_owned(),
                        offset: byte_offset(use_src, "BAD"),
                    }],
                }),
            },
            "c{compat}"
        );
        assert!(
            err.notes.iter().any(|n| n.physical == Physical::Builtin),
            "c{compat}: expected Builtin note for -D macro: {:#?}",
            err.notes
        );
    }
}

/// Absent location (driver error with no source position) -> `Physical::NoLocation`.
#[test]
fn absent_location_reports_no_location() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("noloc-c{compat}"));
        let main_path = s.write("ok.cpp", "int x = 1;\n");
        let cl = argv(&[
            "-std=c++99x",
            &format!("-fclang-compat={compat}"),
            "-fsyntax-only",
            main_path.to_str().unwrap(),
        ]);
        let report = run_front_end("kiln++", &cl, opts_in(&s.0, None), |_| ()).unwrap();
        assert!(report.driver_errors >= 1, "c{compat}");
        let first = report.first_error.as_ref().expect("first_error");
        assert_eq!(first.at, None, "c{compat}");
        assert_eq!(first.physical, Physical::NoLocation, "c{compat}");
        assert_eq!(report.diagnostics[0].location, None, "c{compat}");
        assert_eq!(report.diagnostics[0].physical, Physical::NoLocation, "c{compat}");
    }
}

/// Template instantiation error + attached instantiation note (with `#line`
/// colliding their presumed locations) both carry distinct typed `Physical::Known`.
#[test]
fn template_instantiation_error_and_note_carry_physical_locations() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("tmpl-c{compat}"));
        let src = "\
template <typename T>
int bad_tmpl(T t) {
#line 50 \"virt_tmpl.cpp\"
    return t.missing_member;
}
int call_it() {
#line 50 \"virt_tmpl.cpp\"
    return bad_tmpl(42);
}
";
        let main_path = s.write("tmpl.cpp", src);
        let main_s = main_path.to_str().unwrap();
        // Caret for member-access error sits on `.` in `t.missing_member`.
        let pattern_off = byte_offset(src, ".missing_member");
        let inst_off = byte_offset(src, "bad_tmpl(42)");
        assert_ne!(pattern_off, inst_off);

        let cl =
            argv(&["-std=c++20", &format!("-fclang-compat={compat}"), "-fsyntax-only", main_s]);
        let report =
            run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| fe.main_file.unwrap()).unwrap();
        let fid = report.value.unwrap();

        let err = report
            .diagnostics
            .iter()
            .find(|d| d.level == Level::Error)
            .unwrap_or_else(|| panic!("c{compat}: expected template error"));
        // Primary error is in the template pattern.
        let primary_loc = err.physical.loc().expect("known primary loc");
        assert_eq!(primary_loc.file, fid, "c{compat}");
        assert_eq!(primary_loc.path, main_s, "c{compat}");
        assert_eq!(primary_loc.offset, pattern_off, "c{compat}");
        assert_eq!(err.location.as_ref().unwrap().presumed_file, "virt_tmpl.cpp");
        assert_eq!(err.location.as_ref().unwrap().line, 50);

        // Attached instantiation note is at the instantiation point.
        let inst_note =
            err.notes.iter().find(|n| n.message.contains("in instantiation of")).unwrap_or_else(
                || panic!("c{compat}: missing instantiation note: {:#?}", err.notes),
            );
        let note_loc = inst_note.physical.loc().expect("known note loc");
        assert_eq!(note_loc.file, fid, "c{compat}");
        assert_eq!(note_loc.path, main_s, "c{compat}");
        assert_eq!(note_loc.offset, inst_off, "c{compat}");
        assert_eq!(inst_note.location.as_ref().unwrap().presumed_file, "virt_tmpl.cpp");
        assert_eq!(inst_note.location.as_ref().unwrap().line, 50);
    }
}

/// Deferred diagnostic (flushed at function end after `#line`) carries its
/// real typed `Physical::Known` location.
#[test]
fn deferred_diagnostic_carries_physical_location() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("deferred-c{compat}"));
        let src = "\
int deferred_fn(int x) {
#line 300 \"virt_deferred.cpp\"
    return x << 40;
}
";
        let main_path = s.write("deferred.cpp", src);
        let main_s = main_path.to_str().unwrap();
        let shift_off = byte_offset(src, "<< 40");

        let cl = argv(&[
            "-std=c++20",
            &format!("-fclang-compat={compat}"),
            "-Wshift-count-overflow",
            "-fsyntax-only",
            main_s,
        ]);
        let report =
            run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| fe.main_file.unwrap()).unwrap();
        let fid = report.value.unwrap();

        let warn = report
            .diagnostics
            .iter()
            .find(|d| d.level == Level::Warning && d.message.contains("shift count"))
            .unwrap_or_else(|| {
                panic!("c{compat}: missing deferred shift warning: {:#?}", report.diagnostics)
            });
        assert_eq!(warn.location.as_ref().unwrap().presumed_file, "virt_deferred.cpp");
        assert_eq!(warn.location.as_ref().unwrap().line, 300);
        let p = warn.physical.loc().expect("known loc");
        assert_eq!(p.file, fid, "c{compat}");
        assert_eq!(p.path, main_s, "c{compat}");
        assert_eq!(p.offset, shift_off, "c{compat}");
        assert_eq!(warn.physical.macro_chain(), None);
    }
}

/// Native BMI declaration-image declaration referenced by an attached note
/// resolves to the module source file's real `FileId`, physical path, and
/// exact byte offset.
#[test]
fn bmi_image_loaded_decl_note_resolves_to_module_physical_file() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("bmi-img-c{compat}"));
        let compat_flag = format!("-fclang-compat={compat}");

        let mod_src = "\
export module phys_mod;
export void takes_int(int x);
";
        let mod_path = s.write("phys_mod.cppm", mod_src);
        let pcm_path = s.0.join("phys_mod.pcm");
        let use_src = "\
import phys_mod;
void caller() {
    takes_int(\"bad\");
}
";
        let use_path = s.write("use_mod.cpp", use_src);

        let build_err = SharedBuffer::new();
        let rc = run_as(
            "kiln++",
            &argv(&[
                "-std=c++20",
                &compat_flag,
                "-fkiln-bmi-image",
                "--precompile",
                mod_path.to_str().unwrap(),
                "-o",
                pcm_path.to_str().unwrap(),
            ]),
            Io {
                stdout: Box::new(std::io::sink()),
                stderr: SharedWriter::new(build_err.clone()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(rc, 0, "c{compat} bmi build failed:\n{}", build_err.contents());

        let mfile = format!("-fmodule-file=phys_mod={}", pcm_path.to_str().unwrap());
        let cl = argv(&[
            "-std=c++20",
            &compat_flag,
            "-fkiln-bmi-image",
            &mfile,
            "-fsyntax-only",
            use_path.to_str().unwrap(),
        ]);
        let report = run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| {
            let use_fid = fe.main_file.unwrap();
            let mod_fid = fe
                .sm
                .file_ids()
                .find(|&f| fe.sm.file_name(f).ends_with("phys_mod.cppm"))
                .expect("phys_mod.cppm FileId");
            (use_fid, mod_fid)
        })
        .unwrap();
        let (use_fid, mod_fid) = report.value.unwrap();
        let err = report.diagnostics.iter().find(|d| d.level == Level::Error).unwrap();
        let err_loc = err.physical.loc().expect("known error loc");
        assert_eq!(err_loc.file, use_fid, "c{compat}");
        assert_eq!(err_loc.offset, byte_offset(use_src, "takes_int(\"bad\")"), "c{compat}");

        let note = err
            .notes
            .iter()
            .find(|n| n.message.contains("candidate function not viable"))
            .unwrap_or_else(|| panic!("c{compat}: missing candidate note: {:#?}", err.notes));
        let note_loc = note.physical.loc().expect("known BMI note loc");
        assert_eq!(note_loc.file, mod_fid, "c{compat}");
        assert!(note_loc.path.ends_with("phys_mod.cppm"), "c{compat}: {}", note_loc.path);
        assert_eq!(note_loc.offset, byte_offset(mod_src, "takes_int(int x)"), "c{compat}");
    }
}

/// Capsule-replayed BMI containing `#line` inside the module source resolves
/// attached declaration notes to the module's physical file and offset.
#[test]
fn bmi_capsule_with_line_directive_resolves_to_module_physical_file() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("bmi-line-c{compat}"));
        let compat_flag = format!("-fclang-compat={compat}");

        let mod_line_src = "\
export module phys_mod_line;
#line 900 \"virtual_mod.cppm\"
export void takes_int_line(int x);
";
        let mod_line_path = s.write("phys_mod_line.cppm", mod_line_src);
        let pcm_line_path = s.0.join("phys_mod_line.pcm");
        let use_line_src = "\
import phys_mod_line;
void caller_line() {
    takes_int_line(\"bad\");
}
";
        let use_line_path = s.write("use_mod_line.cpp", use_line_src);
        let build_err = SharedBuffer::new();
        let rc = run_as(
            "kiln++",
            &argv(&[
                "-std=c++20",
                &compat_flag,
                "--precompile",
                mod_line_path.to_str().unwrap(),
                "-o",
                pcm_line_path.to_str().unwrap(),
            ]),
            Io {
                stdout: Box::new(std::io::sink()),
                stderr: SharedWriter::new(build_err.clone()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(rc, 0, "c{compat} bmi-line build failed:\n{}", build_err.contents());

        let mfile = format!("-fmodule-file=phys_mod_line={}", pcm_line_path.to_str().unwrap());
        let cl = argv(&[
            "-std=c++20",
            &compat_flag,
            &mfile,
            "-fsyntax-only",
            use_line_path.to_str().unwrap(),
        ]);
        let report = run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| {
            fe.sm
                .file_ids()
                .find(|&f| fe.sm.file_name(f).ends_with("phys_mod_line.cppm"))
                .expect("phys_mod_line.cppm FileId")
        })
        .unwrap();
        let mod_line_fid = report.value.unwrap();
        let err = report.diagnostics.iter().find(|d| d.level == Level::Error).unwrap();
        let note = err
            .notes
            .iter()
            .find(|n| n.message.contains("candidate function not viable"))
            .unwrap_or_else(|| panic!("c{compat}: missing candidate note: {:#?}", err.notes));
        assert_eq!(note.location.as_ref().unwrap().presumed_file, "virtual_mod.cppm");
        assert_eq!(note.location.as_ref().unwrap().line, 900);
        let phys_loc = note.physical.loc().expect("known BMI-line note loc");
        assert_eq!(phys_loc.file, mod_line_fid, "c{compat}");
        assert!(phys_loc.path.ends_with("phys_mod_line.cppm"), "c{compat}: {}", phys_loc.path);
        assert_eq!(
            phys_loc.offset,
            byte_offset(mod_line_src, "takes_int_line(int x)"),
            "c{compat}"
        );
    }
}

fn assert_unique_expansions(chain: &MacroChain, expected: &[(FileId, u32)], label: &str) {
    let got: Vec<(FileId, u32)> = chain.expansions.iter().map(|e| (e.file, e.offset)).collect();
    assert_eq!(got, expected, "{label}: expansion chain mismatch: {chain:#?}");
    let mut deduped = got.clone();
    deduped.sort_unstable();
    deduped.dedup();
    assert_eq!(deduped.len(), got.len(), "{label}: duplicate sites in chain: {chain:#?}");
    assert_eq!(
        chain.outermost().map(|e| (e.file, e.offset)),
        expected.last().copied(),
        "{label}: outermost mismatch"
    );
}

/// Forwarded macro arguments (`TWICE->ID`, `THRICE->TWICE->ID`, inside `.inc`,
/// and nested macro-call arguments `OUTER_ARG(INNER_ARG(...))`) produce exact,
/// duplicate-free chains ordered innermost to outermost (outermost last).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies four forwarded-argument macro patterns across compat 19 and 22"
)]
fn forwarded_macro_args_twice_thrice_and_in_inc_outermost_last() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("fwd-macro-c{compat}"));
        let inc_src = "int a4 = TWICE(bad_in_inc);\n";
        let _ = s.write("gen/use_twice.inc", inc_src);
        let main_src = "\
#define ID(x) x
#define TWICE(x) ID(x)
#define THRICE(x) TWICE(x)
#define INNER_ARG(a) a
#define OUTER_ARG(b) b
int a1 = TWICE(bad_twice);
int a2 = THRICE(bad_thrice);
int a3 = OUTER_ARG(INNER_ARG(bad_nested_arg));
#include \"gen/use_twice.inc\"
";
        let main_path = s.write("fwd_main.cpp", main_src);
        let main_s = main_path.to_str().unwrap();

        let cl =
            argv(&["-std=c++20", &format!("-fclang-compat={compat}"), "-fsyntax-only", main_s]);
        let report = run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| {
            let main_fid = fe.main_file.unwrap();
            let inc_fid = fe
                .sm
                .file_ids()
                .find(|&f| fe.sm.file_name(f).ends_with("use_twice.inc"))
                .expect("use_twice.inc FileId");
            (main_fid, inc_fid)
        })
        .unwrap();
        let (main_fid, inc_fid) = report.value.unwrap();

        let errs: Vec<_> = report.diagnostics.iter().filter(|d| d.level == Level::Error).collect();
        assert_eq!(errs.len(), 4, "c{compat}: {errs:#?}");

        let id_body = byte_offset(main_src, "x\n#define TWICE");
        let twice_body = byte_offset(main_src, "ID(x)\n#define THRICE");
        let thrice_body = byte_offset(main_src, "TWICE(x)\n#define INNER_ARG");
        let inner_body = byte_offset(main_src, "a\n#define OUTER_ARG");
        let outer_body = byte_offset(main_src, "b\nint a1");

        // TWICE(bad_twice)
        let Physical::Known { loc, macro_chain: Some(chain) } = &errs[0].physical else {
            panic!("c{compat} TWICE: {:?}", errs[0].physical);
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(main_src, "bad_twice")));
        assert_eq!(chain.spelling.as_ref().unwrap().offset, byte_offset(main_src, "bad_twice"));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, id_body),
                (main_fid, twice_body),
                (main_fid, byte_offset(main_src, "TWICE(bad_twice)")),
            ],
            &format!("c{compat} TWICE"),
        );

        // THRICE(bad_thrice)
        let Physical::Known { loc, macro_chain: Some(chain) } = &errs[1].physical else {
            panic!("c{compat} THRICE: {:?}", errs[1].physical);
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(main_src, "bad_thrice")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, id_body),
                (main_fid, twice_body),
                (main_fid, thrice_body),
                (main_fid, byte_offset(main_src, "THRICE(bad_thrice)")),
            ],
            &format!("c{compat} THRICE"),
        );

        // OUTER_ARG(INNER_ARG(bad_nested_arg))
        let Physical::Known { loc, macro_chain: Some(chain) } = &errs[2].physical else {
            panic!("c{compat} OUTER_ARG: {:?}", errs[2].physical);
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(main_src, "bad_nested_arg")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, inner_body),
                (main_fid, byte_offset(main_src, "INNER_ARG(bad_nested_arg)")),
                (main_fid, outer_body),
                (main_fid, byte_offset(main_src, "OUTER_ARG(INNER_ARG")),
            ],
            &format!("c{compat} OUTER_ARG"),
        );

        // TWICE(bad_in_inc) inside included `.inc`
        let Physical::Known { loc, macro_chain: Some(chain) } = &errs[3].physical else {
            panic!("c{compat} TWICE-inc: {:?}", errs[3].physical);
        };
        assert_eq!((loc.file, loc.offset), (inc_fid, byte_offset(inc_src, "bad_in_inc")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, id_body),
                (main_fid, twice_body),
                (inc_fid, byte_offset(inc_src, "TWICE(bad_in_inc)")),
            ],
            &format!("c{compat} TWICE-inc"),
        );
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "verifies fresh, edited-longer, edited-same-len, and deleted BMI sources at compat 19 and 22"
)]
fn run_bmi_staleness_case(use_image: bool) {
    let kind = if use_image { "img" } else { "cap" };
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("bmi-stale-{kind}-c{compat}"));
        let compat_flag = format!("-fclang-compat={compat}");
        let mod_src = "\
export module pm;
export void takes_int(int x);
";
        let mod_path = s.write("pm.cppm", mod_src);
        let pcm_name = format!("pm_{kind}.pcm");
        let use_src = "\
import pm;
void caller() {
    takes_int(\"bad\");
}
";
        let _ = s.write("use.cpp", use_src);

        let mut build_args = vec![
            "-working-directory".to_owned(),
            s.0.to_str().unwrap().to_owned(),
            "-std=c++20".to_owned(),
            compat_flag.clone(),
        ];
        if use_image {
            build_args.push("-fkiln-bmi-image".to_owned());
        }
        build_args.extend(["--precompile".into(), "pm.cppm".into(), "-o".into(), pcm_name.clone()]);
        let build_err = SharedBuffer::new();
        let rc = run_as(
            "kiln++",
            &build_args,
            Io {
                stdout: Box::new(std::io::sink()),
                stderr: SharedWriter::new(build_err.clone()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(rc, 0, "c{compat} {kind} build failed:\n{}", build_err.contents());

        let run_case = |label: &str| {
            let err_buf = SharedBuffer::new();
            let mut cl = vec!["-std=c++20".to_owned(), compat_flag.clone()];
            if use_image {
                cl.push("-fkiln-bmi-image".to_owned());
            }
            cl.extend([
                format!("-fmodule-file=pm={pcm_name}"),
                "-fsyntax-only".into(),
                "use.cpp".into(),
            ]);
            let report = run_front_end(
                "kiln++",
                &cl,
                opts_in(&s.0, Some(SharedWriter::new(err_buf.clone()))),
                |fe| fe.sm.loaded_file(Path::new("pm.cppm")),
            )
            .unwrap();
            let err = report
                .diagnostics
                .iter()
                .find(|d| d.level == Level::Error)
                .unwrap_or_else(|| panic!("c{compat} {kind} {label}: missing error"));
            let note = err
                .notes
                .iter()
                .find(|n| n.message.contains("candidate function not viable"))
                .unwrap_or_else(|| {
                    panic!("c{compat} {kind} {label}: missing note: {:#?}", err.notes)
                })
                .clone();
            (report.value.flatten(), note, err_buf.contents())
        };

        // (a) Fresh module source on disk -> Known pointing to the disk file.
        let (disk_fid, fresh_note, fresh_text) = run_case("fresh");
        let fresh_loc = fresh_note.physical.loc().expect("fresh BMI note must be Known");
        assert_eq!(Some(fresh_loc.file), disk_fid, "c{compat} {kind} fresh FileId");
        assert_eq!(fresh_loc.path, "pm.cppm", "c{compat} {kind} fresh path");
        assert_eq!(fresh_loc.offset, byte_offset(mod_src, "takes_int(int x)"), "c{compat} {kind}");
        assert!(fresh_text.contains("candidate function not viable"), "{fresh_text}");

        // (b) Edited module source (prepended 40-byte comment) -> NoLocation, text preserved.
        std::fs::write(&mod_path, format!("// a longer comment line inserted here\n{mod_src}"))
            .unwrap();
        let (_, grown_note, grown_text) = run_case("edited-longer");
        assert_eq!(grown_note.physical, Physical::NoLocation, "c{compat} {kind} edited-longer");
        assert!(grown_text.contains("candidate function not viable"), "{grown_text}");

        // (c) Edited module source (same byte length, different bytes) -> NoLocation, text preserved.
        let same_len_src = "\
export module pm;
export void takes_int(int y);
";
        assert_eq!(same_len_src.len(), mod_src.len());
        std::fs::write(&mod_path, same_len_src).unwrap();
        let (_, same_len_note, same_len_text) = run_case("edited-same-len");
        assert_eq!(
            same_len_note.physical,
            Physical::NoLocation,
            "c{compat} {kind} edited-same-len"
        );
        assert!(same_len_text.contains("candidate function not viable"), "{same_len_text}");

        // (d) Deleted module source -> NoLocation, text preserved.
        std::fs::remove_file(&mod_path).unwrap();
        let (_, deleted_note, deleted_text) = run_case("deleted");
        assert_eq!(deleted_note.physical, Physical::NoLocation, "c{compat} {kind} deleted");
        assert!(deleted_text.contains("candidate function not viable"), "{deleted_text}");
    }
}

/// Stale (edited longer, edited same-length) or deleted module source behind a
/// capsule BMI returns `Physical::NoLocation` while fresh source returns
/// `Physical::Known` and text output stays intact.
#[test]
fn bmi_capsule_fresh_stale_and_deleted_module_source() {
    run_bmi_staleness_case(false);
}

/// Stale (edited longer, edited same-length) or deleted module source behind a
/// `-fkiln-bmi-image` BMI returns `Physical::NoLocation` while fresh source
/// returns `Physical::Known` and text output stays intact.
#[test]
fn bmi_image_fresh_stale_and_deleted_module_source() {
    run_bmi_staleness_case(true);
}

/// Intermediate macros between a forwarded argument and an enclosing macro
/// (`WNEG(bad_wneg)`, `WRAPP(bad_wrapp)`, `bad_p` in `WRAPP`, `ID(NEG(bad))`,
/// `W3(bad)`, `TWICE(NEG(bad))`, and `WNEG` inside `.inc`) preserve every
/// intermediate macro up to the join without duplicating the outermost site.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies intermediate-macro forwarded-arg chains across compat 19 and 22"
)]
fn intermediate_macros_in_forwarded_args_preserve_full_chain_up_to_join() {
    for compat in [19u32, 22] {
        let s = Scratch::new(&format!("inter-macro-c{compat}"));
        let inc_src = "int a7 = WNEG(bad_wneg_inc);\n";
        let _ = s.write("gen/use_wneg.inc", inc_src);
        let src = "\
#define ID(x) x
#define TWICE(x) ID(x)
#define PAREN(y) (y + bad_p)
#define WRAPP(x) ID(PAREN(x))
#define NEG(y) -y
#define WNEG(x) ID(NEG(x))
#define W3(x) ID(PAREN(NEG(x)))
int a3 = WRAPP(bad_wrapp);
int a4 = WNEG(bad_wneg);
int a5 = ID(NEG(bad_direct));
int a6 = W3(bad_w3);
int a8 = TWICE(NEG(bad_twice_neg));
#include \"gen/use_wneg.inc\"
";
        let main_path = s.write("w.cpp", src);
        let main_s = main_path.to_str().unwrap();

        let cl =
            argv(&["-std=c++20", &format!("-fclang-compat={compat}"), "-fsyntax-only", main_s]);
        let report = run_front_end("kiln++", &cl, opts_in(&s.0, None), |fe| {
            let main_fid = fe.main_file.unwrap();
            let inc_fid = fe
                .sm
                .file_ids()
                .find(|&f| fe.sm.file_name(f).ends_with("use_wneg.inc"))
                .expect("use_wneg.inc FileId");
            (main_fid, inc_fid)
        })
        .unwrap();
        let (main_fid, inc_fid) = report.value.unwrap();

        let id_x = byte_offset(src, "x\n#define TWICE");
        let twice_id = byte_offset(src, "ID(x)\n#define PAREN");
        let paren_y = byte_offset(src, "y + bad_p");
        let wrapp_id = byte_offset(src, "ID(PAREN(x))");
        let wrapp_paren = byte_offset(src, "PAREN(x))");
        let neg_y = byte_offset(src, "y\n#define WNEG");
        let wneg_id = byte_offset(src, "ID(NEG(x))");
        let wneg_neg = byte_offset(src, "NEG(x))");
        let w3_id = byte_offset(src, "ID(PAREN(NEG(x)))");
        let w3_paren = byte_offset(src, "PAREN(NEG(x)))");
        let w3_neg = byte_offset(src, "NEG(x)))");

        let find_err = |ident: &str, occur: usize| {
            report
                .diagnostics
                .iter()
                .filter(|d| d.level == Level::Error && d.message.contains(ident))
                .nth(occur)
                .unwrap_or_else(|| {
                    panic!(
                        "c{compat}: missing error for {ident}#{occur}: {:#?}",
                        report.diagnostics
                    )
                })
        };

        // WRAPP(bad_wrapp): [y@PAREN, PAREN@WRAPP, x@ID, ID@WRAPP, WRAPP@use]
        let Physical::Known { loc, macro_chain: Some(chain) } =
            &find_err("'bad_wrapp'", 0).physical
        else {
            panic!("c{compat} bad_wrapp");
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(src, "bad_wrapp")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, paren_y),
                (main_fid, wrapp_paren),
                (main_fid, id_x),
                (main_fid, wrapp_id),
                (main_fid, byte_offset(src, "WRAPP(bad_wrapp)")),
            ],
            &format!("c{compat} bad_wrapp"),
        );

        // bad_p inside WRAPP(bad_wrapp): [PAREN@WRAPP, x@ID, ID@WRAPP, WRAPP@use]
        let Physical::Known { loc, macro_chain: Some(chain) } = &find_err("'bad_p'", 0).physical
        else {
            panic!("c{compat} bad_p");
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(src, "WRAPP(bad_wrapp)")));
        assert_eq!(chain.spelling.as_ref().unwrap().offset, byte_offset(src, "bad_p)"));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, wrapp_paren),
                (main_fid, id_x),
                (main_fid, wrapp_id),
                (main_fid, byte_offset(src, "WRAPP(bad_wrapp)")),
            ],
            &format!("c{compat} bad_p"),
        );

        // WNEG(bad_wneg): [y@NEG, NEG@WNEG, x@ID, ID@WNEG, WNEG@use]
        let Physical::Known { loc, macro_chain: Some(chain) } = &find_err("'bad_wneg'", 0).physical
        else {
            panic!("c{compat} bad_wneg");
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(src, "bad_wneg")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, neg_y),
                (main_fid, wneg_neg),
                (main_fid, id_x),
                (main_fid, wneg_id),
                (main_fid, byte_offset(src, "WNEG(bad_wneg)")),
            ],
            &format!("c{compat} bad_wneg"),
        );

        // ID(NEG(bad_direct)): [y@NEG, NEG@use, x@ID, ID@use]
        let Physical::Known { loc, macro_chain: Some(chain) } =
            &find_err("'bad_direct'", 0).physical
        else {
            panic!("c{compat} bad_direct");
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(src, "bad_direct")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, neg_y),
                (main_fid, byte_offset(src, "NEG(bad_direct)")),
                (main_fid, id_x),
                (main_fid, byte_offset(src, "ID(NEG(bad_direct))")),
            ],
            &format!("c{compat} bad_direct"),
        );

        // W3(bad_w3): [y@NEG, NEG@W3, y@PAREN, PAREN@W3, x@ID, ID@W3, W3@use]
        let Physical::Known { loc, macro_chain: Some(chain) } = &find_err("'bad_w3'", 0).physical
        else {
            panic!("c{compat} bad_w3");
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(src, "bad_w3")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, neg_y),
                (main_fid, w3_neg),
                (main_fid, paren_y),
                (main_fid, w3_paren),
                (main_fid, id_x),
                (main_fid, w3_id),
                (main_fid, byte_offset(src, "W3(bad_w3)")),
            ],
            &format!("c{compat} bad_w3"),
        );

        // TWICE(NEG(bad_twice_neg)): [y@NEG, NEG@use, x@ID, ID@TWICE, TWICE@use]
        let Physical::Known { loc, macro_chain: Some(chain) } =
            &find_err("'bad_twice_neg'", 0).physical
        else {
            panic!("c{compat} bad_twice_neg");
        };
        assert_eq!((loc.file, loc.offset), (main_fid, byte_offset(src, "bad_twice_neg")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, neg_y),
                (main_fid, byte_offset(src, "NEG(bad_twice_neg)")),
                (main_fid, id_x),
                (main_fid, twice_id),
                (main_fid, byte_offset(src, "TWICE(NEG(bad_twice_neg))")),
            ],
            &format!("c{compat} bad_twice_neg"),
        );

        // WNEG(bad_wneg_inc) inside `.inc`: [y@NEG, NEG@WNEG, x@ID, ID@WNEG, WNEG@inc]
        let Physical::Known { loc, macro_chain: Some(chain) } =
            &find_err("'bad_wneg_inc'", 0).physical
        else {
            panic!("c{compat} bad_wneg_inc");
        };
        assert_eq!((loc.file, loc.offset), (inc_fid, byte_offset(inc_src, "bad_wneg_inc")));
        assert_unique_expansions(
            chain,
            &[
                (main_fid, neg_y),
                (main_fid, wneg_neg),
                (main_fid, id_x),
                (main_fid, wneg_id),
                (inc_fid, byte_offset(inc_src, "WNEG(bad_wneg_inc)")),
            ],
            &format!("c{compat} bad_wneg_inc"),
        );
    }
}
