//! The preprocessing library entry (`kiln_driver::front_end::run_preprocess`,
//! spec/driver.md "Preprocessing library entry", WP-5469): one `-E`
//! preprocessing job in process without parsing, drained to EOF, handing the
//! closure the finished preprocessing record, source manager, interner,
//! diagnostics, consulted paths, and lookup log.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_diag::{DiagId, SharedBuffer};
use kiln_driver::SharedWriter;
use kiln_driver::env::Environment;
use kiln_driver::front_end::{
    Consulted, ConsultedKind, Content, CutCause, CutPoint, FrontEndError, FrontEndOptions,
    PreprocessUnit, RecordGap, UnitEnd, Withheld, run_preprocess,
};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::{
    DumpOptions, Found, PpOptions, PpRecordScope, Preprocessor, RecordFlags, RestoredWhy, Shadow,
    SkippedIncResolution, VolatileFn,
};
use kiln_source::{Overlay, SourceManager};

const TARGET_X86: &str = "--target=x86_64-unknown-linux-gnu";
const TARGET_AARCH64: &str = "--target=aarch64-unknown-linux-gnu";

struct Scratch(scratch::ScratchDir);

impl Scratch {
    fn new(name: &str) -> Scratch {
        Scratch(scratch::scratch(name))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> String {
        let p = self.0.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|&s| s.to_owned()).collect()
}

fn bin_for(argv0: &str) -> std::path::PathBuf {
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln"));
    if argv0 == "kiln++" { kiln.with_file_name("kiln++") } else { kiln.to_path_buf() }
}

fn assert_dump_parity(argv0: &str, main: &str, cl: &[String]) {
    let cli = Command::new(bin_for(argv0)).args(cl).output().unwrap();
    assert!(cli.status.success(), "{argv0} {main}: {}", String::from_utf8_lossy(&cli.stderr));
    let cli_dump = String::from_utf8(cli.stdout).unwrap();
    assert!(!cli_dump.is_empty(), "{main}: empty dump");
    for needle in ["tok ", "inc ", "skipped-inc ", "def ", "exp ", "cond "] {
        assert!(cli_dump.contains(needle), "{main}: missing `{needle}` in:\n{cli_dump}");
    }

    let buf = SharedBuffer::new();
    let mut opts = FrontEndOptions::default();
    opts.stderr = Some(SharedWriter::new(buf.clone()));
    let r = run_preprocess(argv0, cl, opts, |u| {
        let rec = u.pp.record().expect("record enabled by -fkiln-dump-pp-record");
        rec.dump_with(u.sm, u.interner, u.macro_tokens, DumpOptions::default())
    })
    .unwrap();
    assert_eq!(r.unit_end, UnitEnd::Complete, "{main}: {:?}", r.first_error);
    assert_eq!((r.errors, r.fatal), (0, false), "{main}: {:?}", r.first_error);
    assert_eq!(buf.contents(), "", "{main}: no diagnostics or -E text on stderr");
    let lib_dump = r.into_value().unwrap();
    assert_eq!(lib_dump, cli_dump, "{main}: byte-for-byte parity with -fkiln-dump-pp-record");

    // Options-driven recording without `-fkiln-dump-pp-record` on CLI matches the same dump.
    let cl_no_dump: Vec<String> = cl
        .iter()
        .filter(|a| *a != "-fkiln-dump-pp-record" && *a != "-fkiln-pp-record-resolve-skipped")
        .cloned()
        .collect();
    let mut opts2 = FrontEndOptions::default();
    opts2.pp_record = true;
    opts2.pp_record_resolve_skipped = true;
    let r2 = run_preprocess(argv0, &cl_no_dump, opts2, |u| {
        let rec = u.pp.record().expect("record enabled by FrontEndOptions");
        rec.dump_with(u.sm, u.interner, u.macro_tokens, DumpOptions::default())
    })
    .unwrap();
    assert_eq!(r2.unit_end, UnitEnd::Complete, "{main} (options)");
    assert_eq!(r2.into_value().unwrap(), cli_dump, "{main}: options parity");

    // Structure-scope parity.
    let mut cl_struct = cl.to_vec();
    cl_struct.push("-fkiln-pp-record=structure".to_owned());
    let cli_s = Command::new(bin_for(argv0)).args(&cl_struct).output().unwrap();
    assert!(cli_s.status.success(), "{main} structure: {}", String::from_utf8_lossy(&cli_s.stderr));
    let cli_s_dump = String::from_utf8(cli_s.stdout).unwrap();
    let mut opts_s = FrontEndOptions::default();
    opts_s.pp_record = true;
    opts_s.pp_record_scope = PpRecordScope::Structure;
    opts_s.pp_record_resolve_skipped = true;
    let r_s = run_preprocess(argv0, &cl_no_dump, opts_s, |u| {
        assert!(u.macro_tokens.is_empty(), "Structure scope collects no macro tokens");
        u.pp.record().unwrap().dump_with(u.sm, u.interner, u.macro_tokens, DumpOptions::default())
    })
    .unwrap();
    assert_eq!(r_s.unit_end, UnitEnd::Complete);
    assert_eq!(r_s.into_value().unwrap(), cli_s_dump, "{main}: structure parity");
}

/// (a) Byte-identical dump parity for C, C++, and `.S` (assembler-with-cpp).
#[test]
fn dump_parity_c_cxx_and_asm_with_cpp() {
    let s = Scratch::new("pp-parity");
    let pre = s.write("pre.h", b"#define PRE_VAL 10\n");
    let imac = s.write("imac.h", b"#define IMAC_ADD(x) ((x) + 1)\nint discarded_by_imacros;\n");
    s.write("inc/local.h", b"#define FROM_LOCAL(a) (PRE_VAL + (a))\n");
    s.write("inc/skipped.h", b"#define NEVER_SEEN 99\n");
    s.write("inc/probe.h", b"/* probe hit */\n");
    let inc_dir = s.path("inc");

    let c_main = s.write(
        "unit.c",
        b"#include \"local.h\"\n\
          #if defined(__x86_64__) && __has_include(\"probe.h\") && !__has_include(\"missing_probe.h\")\n\
          int c_val = IMAC_ADD(FROM_LOCAL(3));\n\
          #else\n\
          #include \"skipped.h\"\n\
          #endif\n",
    );
    let cxx_main = s.write(
        "unit.cpp",
        b"#include \"local.h\"\n\
          #if defined(__cplusplus) && __has_include(\"probe.h\") && !__has_include(\"missing_probe.h\")\n\
          constexpr int cxx_val = IMAC_ADD(FROM_LOCAL(5));\n\
          #else\n\
          #include \"skipped.h\"\n\
          #endif\n",
    );
    let asm_main = s.write(
        "unit.S",
        b"#include \"local.h\"\n\
          #if defined(__ASSEMBLER__) && defined(__x86_64__) && __has_include(\"probe.h\")\n\
          .globl sym\n\
          sym:\n\
              movq $IMAC_ADD(FROM_LOCAL(7)), %rax\n\
          #else\n\
          #include \"skipped.h\"\n\
          #endif\n",
    );

    for (argv0, main, extra) in [
        ("kiln", &c_main, vec!["-std=c11"]),
        ("kiln++", &cxx_main, vec!["-std=c++20"]),
        ("kiln++", &asm_main, vec![]),
    ] {
        let mut cl = vec![
            "-E".to_owned(),
            TARGET_X86.to_owned(),
            "-I".to_owned(),
            inc_dir.clone(),
            "-include".to_owned(),
            pre.clone(),
            "-imacros".to_owned(),
            imac.clone(),
            "-fkiln-dump-pp-record".to_owned(),
            "-fkiln-pp-record-resolve-skipped".to_owned(),
        ];
        cl.extend(extra.iter().map(|&e| e.to_owned()));
        cl.push(main.clone());
        assert_dump_parity(argv0, main, &cl);
    }
}

/// (a, continued) C/C++ headers, `.sx`, and `-x assembler-with-cpp` are accepted.
#[test]
fn accepts_headers_sx_and_explicit_asm_with_cpp() {
    let s = Scratch::new("pp-headers-sx");
    let c_hdr = s.write("hdr.h", b"#define H_C 1\nint h = H_C;\n");
    let cxx_hdr = s.write("hdr.hpp", b"#define H_CXX 2\nconstexpr int h = H_CXX;\n");
    let sx = s.write("extra.sx", b"#if defined(__ASSEMBLER__)\nnop\n#endif\n");
    let x_asm = s.write("raw.txt", b"#if defined(__ASSEMBLER__)\nnop\n#endif\n");
    for (argv0, cl, expect_asm) in [
        ("kiln", argv(&["-E", TARGET_X86, &c_hdr]), false),
        ("kiln", argv(&["-E", TARGET_X86, "-x", "c-header", &c_hdr]), false),
        ("kiln++", argv(&["-E", TARGET_X86, &cxx_hdr]), false),
        ("kiln++", argv(&["-E", TARGET_X86, "-x", "c++-header", &cxx_hdr]), false),
        ("kiln++", argv(&["-E", TARGET_X86, &sx]), true),
        ("kiln++", argv(&["-E", TARGET_X86, "-x", "assembler-with-cpp", &x_asm]), true),
    ] {
        let mut opts = FrontEndOptions::default();
        opts.pp_record = true;
        let r = run_preprocess(argv0, &cl, opts, |u| (u.asm, u.main_file.is_some())).unwrap();
        assert_eq!(r.unit_end, UnitEnd::Complete, "{cl:?}: {:?}", r.first_error);
        assert_eq!(r.into_value().unwrap(), (expect_asm, true), "{cl:?}");
    }
}

fn verify_rich_asm_unit(
    u: &PreprocessUnit<'_, '_>,
    entered: &[&str],
    skipped: &str,
    probe_found: &str,
    probe_found_bytes: &[u8],
    resolve_skipped: bool,
) -> u64 {
    assert!(u.asm);
    assert_eq!(u.target.triple.to_string(), "x86_64-unknown-linux-gnu");
    assert_eq!(u.unit_end, &UnitEnd::Complete);
    assert_eq!((u.diags.error_count(), u.diags.warning_count()), (0, 0));

    let main_id = u.main_file.expect("main_file set");
    assert_eq!(u.sm.file_name(main_id), entered[0]);

    let rec = u.pp.record().expect("record present");
    assert!(
        rec.gaps().contains(RecordFlags::SHADOW_INCOMPLETE),
        "assembler-with-cpp shadow sets SHADOW_INCOMPLETE"
    );
    assert_eq!(RecordGap::from_record(rec), None, "SHADOW_INCOMPLETE alone is not a gap");

    let loaded_names: Vec<&str> = u.sm.file_ids().map(|f| u.sm.file_name(f)).collect();
    for &expected in entered {
        assert!(
            loaded_names.contains(&expected),
            "missing `{expected}` in SourceManager: {loaded_names:?}"
        );
    }
    let inc_files: Vec<&str> =
        rec.incs().iter().filter_map(|inc| inc.file.map(|f| u.sm.file_name(f))).collect();
    for &expected in &entered[1..] {
        assert!(inc_files.contains(&expected), "missing `{expected}` in rec.incs(): {inc_files:?}");
    }

    let skipped_incs = rec.skipped_inclusions();
    assert_eq!(skipped_incs.len(), 1, "{skipped_incs:?}");
    assert_eq!(skipped_incs[0].written.as_ref(), "\"skipped.h\"");
    if resolve_skipped {
        match skipped_incs[0].resolution {
            SkippedIncResolution::Found(f) => assert_eq!(u.sm.file_name(f), skipped),
            other => panic!("expected Found(skipped.h), got {other:?}"),
        }
    } else {
        assert_eq!(skipped_incs[0].resolution, SkippedIncResolution::Unresolved);
    }

    assert_eq!(
        u.consulted,
        &[Consulted {
            kind: ConsultedKind::Probe,
            path: probe_found.to_owned(),
            content: Some(Content::of(probe_found_bytes)),
            bytes: None,
        }]
    );

    let log = u.lookups.expect("record_lookups enabled");
    assert!(
        log.lookups.iter().any(|l| l.name == "probe_found.h" && l.found != Found::Missing),
        "found probe missing from LookupLog: {:?}",
        log.lookups
    );
    assert!(
        log.lookups.iter().any(|l| l.name == "probe_missing.h" && l.found == Found::Missing),
        "missing probe missing from LookupLog: {:?}",
        log.lookups
    );
    if resolve_skipped {
        assert!(
            log.lookups
                .iter()
                .any(|l| l.name == "skipped.h" && l.skipped_probe && l.found != Found::Missing),
            "skipped probe missing from LookupLog: {:?}",
            log.lookups
        );
    }

    let expanded_names: Vec<&str> =
        rec.exps().iter().map(|e| u.interner.as_str(rec.def(e.def).def.name())).collect();
    for m in ["ASM_FUNC", "MAGIC_IMM", "CMD_REG", "CMD_RET"] {
        assert!(expanded_names.contains(&m), "expected expansion of `{m}`: {expanded_names:?}");
    }
    u.tokens
}

/// (b) Rich `.S` assembler-with-cpp test: `__x86_64__`, `__ASSEMBLER__`,
/// entered `#include`, `-include`, `-imacros`, skipped `#include` (with and
/// without `-fkiln-pp-record-resolve-skipped`), found and missing
/// `__has_include`, header macro expanded inside assembly text, unterminated
/// `'`, `# comment`, `# 12 text`, `$1`, `@`, shadow preprocessing
/// (`SHADOW_INCOMPLETE` alone stays `Complete`), and output options ignored.
#[test]
fn rich_assembler_with_cpp() {
    let s = Scratch::new("pp-rich-asm");
    let cmd_pre = s.write("cmd_pre.h", b"#define CMD_REG %rdi\n");
    let cmd_imac = s.write("cmd_imac.h", b"#define CMD_RET ret\nignored tokens;\n");
    let prefix =
        s.write("inc/prefix.h", b"#define ASM_FUNC(name) .globl name\n#define MAGIC_IMM 42\n");
    let skipped = s.write("inc/skipped.h", b"#define SKIPPED_MACRO 0\n");
    let probe_found_bytes = b"/* probe target */\n";
    let probe_found = s.write("inc/probe_found.h", probe_found_bytes);
    let inc_dir = s.path("inc");

    let asm_src = b"\
#if defined(__x86_64__) && defined(__ASSEMBLER__)\n\
#include \"prefix.h\"\n\
#else\n\
#include \"skipped.h\"\n\
#endif\n\
#if __has_include(\"probe_found.h\") && !__has_include(\"probe_missing.h\")\n\
# comment line with apostrophe: don't fail\n\
# 12 text\n\
.text\n\
ASM_FUNC(entry_point)\n\
.type entry_point, @function\n\
entry_point:\n\
    // single quote in comment: can't break\n\
    .byte 'a\n\
    movb $'b, %al\n\
    movq $1, CMD_REG\n\
    movq $MAGIC_IMM, %rax\n\
    call helper@PLT\n\
    CMD_RET\n\
#else\n\
#error probes failed\n\
#endif\n";
    let main = s.write("entry.S", asm_src);
    let out_file = s.path("should_not_exist.s");
    let dep_file = s.path("should_not_exist.d");
    let entered = [main.as_str(), cmd_pre.as_str(), cmd_imac.as_str(), prefix.as_str()];

    for resolve_skipped in [false, true] {
        let mut cl = argv(&[
            "-E",
            TARGET_X86,
            "-I",
            &inc_dir,
            "-include",
            &cmd_pre,
            "-imacros",
            &cmd_imac,
            "-o",
            &out_file,
            "-MD",
            "-MF",
            &dep_file,
            "-MT",
            "entry.o",
            "-MQ",
            "entry_q.o",
            "-MP",
            &main,
        ]);
        if resolve_skipped {
            cl.push("-fkiln-pp-record-resolve-skipped".to_owned());
        }

        let buf = SharedBuffer::new();
        let mut opts = FrontEndOptions::default();
        opts.stderr = Some(SharedWriter::new(buf.clone()));
        opts.pp_record = true;
        opts.record_lookups = true;
        opts.pp_shadow = Some(Shadow::new(VolatileFn(Arc::new(|_| true))));

        let r = run_preprocess("kiln++", &cl, opts, |u| {
            verify_rich_asm_unit(
                u,
                &entered,
                &skipped,
                &probe_found,
                probe_found_bytes,
                resolve_skipped,
            )
        })
        .unwrap();

        assert_eq!(r.unit_end, UnitEnd::Complete, "resolve_skipped={resolve_skipped}");
        assert_eq!((r.errors, r.warnings, r.fatal), (0, 0, false));
        assert!(r.into_value().unwrap() > 0);
        assert_eq!(buf.contents(), "", "no -E text or diagnostics written to stderr");
        assert!(!Path::new(&out_file).exists(), "-o file must not be created");
        assert!(!Path::new(&dep_file).exists(), "-MF dep file must not be created");
    }
}

/// (c) Target switching and multi-call isolation in one process.
#[test]
fn target_switching_and_isolation() {
    let s = Scratch::new("pp-target-switch");
    let main = s.write(
        "arch.S",
        b"#if defined(__aarch64__)\n\
          #define ARCH_CODE 64\n\
          #elif defined(__x86_64__)\n\
          #define ARCH_CODE 86\n\
          #else\n\
          #error unexpected target\n\
          #endif\n\
          .long ARCH_CODE\n",
    );

    let run_target = |target_flag: &str| {
        let mut opts = FrontEndOptions::default();
        opts.pp_record = true;
        let cl = argv(&["-E", target_flag, &main]);
        let r = run_preprocess("kiln++", &cl, opts, |u| {
            let rec = u.pp.record().unwrap();
            let expanded_code: Vec<String> =
                u.macro_tokens.iter().map(|(_, sp)| sp.clone()).collect();
            let cond_outcomes: Vec<bool> =
                rec.conds().iter().map(|c| c.outcome() == kiln_pp::CondOutcome::Taken).collect();
            (u.target.triple.to_string(), expanded_code, cond_outcomes)
        })
        .unwrap();
        assert_eq!(r.unit_end, UnitEnd::Complete, "{target_flag}: {:?}", r.first_error);
        assert_eq!((r.errors, r.fatal), (0, false));
        r.into_value().unwrap()
    };

    let arm1 = run_target(TARGET_AARCH64);
    let x86 = run_target(TARGET_X86);
    let arm2 = run_target(TARGET_AARCH64);

    assert_eq!(arm1.0, "aarch64-unknown-linux-gnu");
    assert_eq!(x86.0, "x86_64-unknown-linux-gnu");
    assert_eq!(arm1.1, vec!["64"]);
    assert_eq!(x86.1, vec!["86"]);
    assert_ne!(arm1.2, x86.2, "different #if/#elif arms must be taken");
    assert_eq!(arm1, arm2, "repeated call after target switch must be identical");
}

/// (d) Incomplete runs are withheld and distinguishable by cause and position.
#[test]
fn incomplete_runs_are_withheld_and_distinguishable() {
    let s = Scratch::new("pp-incomplete");

    // 1. Clean run with pp_record OFF is still Complete.
    let clean = s.write("clean.c", b"#define OK 1\nint x = OK;\n");
    let r = run_preprocess(
        "kiln",
        &argv(&["-E", TARGET_X86, &clean]),
        FrontEndOptions::default(),
        |u| {
            assert!(u.pp.record().is_none());
            u.tokens
        },
    )
    .unwrap();
    assert_eq!(r.unit_end, UnitEnd::Complete);
    assert!(r.into_value().unwrap() > 0);

    // 2. Missing `#include` -> Fatal(pp_file_not_found) with position.
    let missing_inc = s.write("missing_inc.c", b"int a;\n#include \"does_not_exist.h\"\nint b;\n");
    let calls = AtomicUsize::new(0);
    let r = run_preprocess(
        "kiln",
        &argv(&["-E", TARGET_X86, &missing_inc]),
        FrontEndOptions::default(),
        |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        },
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(r.fatal && r.errors >= 1);
    let first = r.first_error.as_ref().unwrap();
    assert_eq!(first.id, Some(DiagId::pp_file_not_found));
    assert_eq!(first.at.as_ref().unwrap().line, 2);
    let cut = r.unit_end.cut_short().expect("missing include is CutShort").clone();
    assert_eq!(cut.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    assert!(matches!(&cut.at, CutPoint::At(p) if p.path == missing_inc), "{cut:?}");
    assert_eq!(r.into_value(), Err(Withheld::CutShort(cut)));

    // 3. `#error` -> Error(Some(pp_error_directive)) with position.
    let err_dir = s.write("err_dir.c", b"int a;\n#error \"stop here\"\nint b;\n");
    let calls = AtomicUsize::new(0);
    let r = run_preprocess(
        "kiln",
        &argv(&["-E", TARGET_X86, &err_dir]),
        FrontEndOptions::default(),
        |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        },
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(!r.fatal && r.errors == 1);
    let first = r.first_error.as_ref().unwrap();
    assert_eq!(first.id, Some(DiagId::pp_error_directive));
    assert_eq!(first.at.as_ref().unwrap().line, 2);
    let cut = r.unit_end.cut_short().expect("#error is CutShort").clone();
    assert_eq!(cut.cause, CutCause::Error(Some(DiagId::pp_error_directive)));
    assert!(matches!(&cut.at, CutPoint::At(p) if p.path == err_dir), "{cut:?}");
    assert_eq!(r.into_value(), Err(Withheld::CutShort(cut)));

    // 4. Unterminated `#if` -> Error(Some(pp_unterminated_conditional)) with position.
    let unterm = s.write("unterm.c", b"#if 1\nint x;\n");
    let calls = AtomicUsize::new(0);
    let r = run_preprocess(
        "kiln",
        &argv(&["-E", TARGET_X86, &unterm]),
        FrontEndOptions::default(),
        |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        },
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(!r.fatal && r.errors == 1);
    let first = r.first_error.as_ref().unwrap();
    assert_eq!(first.id, Some(DiagId::pp_unterminated_conditional));
    assert_eq!(first.at.as_ref().unwrap().line, 1);
    let cut = r.unit_end.cut_short().expect("unterminated #if is CutShort").clone();
    assert_eq!(cut.cause, CutCause::Error(Some(DiagId::pp_unterminated_conditional)));
    assert!(matches!(&cut.at, CutPoint::At(p) if p.path == unterm), "{cut:?}");
    assert_eq!(r.into_value(), Err(Withheld::CutShort(cut)));
}

/// (d, continued) Error limit, `-Wfatal-errors`, overlay loader failure, and
/// `call_on_cut_short`.
#[test]
fn incomplete_runs_error_limit_overlay_and_call_on_cut_short() {
    let s = Scratch::new("pp-incomplete-2");
    let err_dir = s.write("err_dir.c", b"int a;\n#error \"stop here\"\nint b;\n");

    // 5. Error limit exceeded -> ErrorLimit { error: pp_error_directive }.
    let two_errs = s.write("two_errs.c", b"#error \"one\"\n#error \"two\"\n");
    let mut lim_opts = FrontEndOptions::default();
    lim_opts.error_limit = Some(1);
    let r =
        run_preprocess("kiln", &argv(&["-E", TARGET_X86, &two_errs]), lim_opts, |_| ()).unwrap();
    assert!(r.fatal && r.errors == 2);
    let cut = r.unit_end.cut_short().expect("error limit is CutShort").clone();
    assert_eq!(cut.cause, CutCause::ErrorLimit { error: DiagId::pp_error_directive });
    assert!(matches!(&cut.at, CutPoint::At(p) if p.path == two_errs), "{cut:?}");
    assert_eq!(r.into_value(), Err(Withheld::CutShort(cut)));

    // 6. `-Wfatal-errors` turns `#error` into Fatal(pp_error_directive).
    let r = run_preprocess(
        "kiln",
        &argv(&["-E", TARGET_X86, "-Wfatal-errors", &err_dir]),
        FrontEndOptions::default(),
        |_| (),
    )
    .unwrap();
    assert!(r.fatal && r.errors == 1);
    let cut = r.unit_end.cut_short().expect("-Wfatal-errors is CutShort").clone();
    assert_eq!(cut.cause, CutCause::Fatal(DiagId::pp_error_directive));
    assert_eq!(r.into_value(), Err(Withheld::CutShort(cut)));

    // 7. Overlay loader failure -> OverlayLoad.
    let ov_hdr = s.0.join("ov_hdr.h");
    s.write("ov_hdr.h", b"int ok;\n");
    let ov_main = s.write("ov_main.c", b"#include \"ov_hdr.h\"\n");
    let mut ov = Overlay::new();
    let fail: kiln_source::Loader = Box::new(|| Err(std::io::Error::other("loader boom")));
    ov.replace_with(&ov_hdr, fail).unwrap();
    let mut ov_opts = FrontEndOptions::default();
    ov_opts.overlay = Some(Arc::new(ov));
    let r = run_preprocess("kiln", &argv(&["-E", TARGET_X86, &ov_main]), ov_opts, |_| ()).unwrap();
    assert_eq!(r.overlay_failures.len(), 1);
    let cut = r.unit_end.cut_short().expect("overlay failure is CutShort").clone();
    assert_eq!(cut.cause, CutCause::OverlayLoad);
    assert_eq!(cut.at, CutPoint::Unlocated);
    assert_eq!(r.into_value(), Err(Withheld::CutShort(cut)));

    // 8. `call_on_cut_short = true` calls closure while `into_value()` still withholds.
    let mut cut_opts = FrontEndOptions::default();
    cut_opts.call_on_cut_short = true;
    let r = run_preprocess("kiln", &argv(&["-E", TARGET_X86, &err_dir]), cut_opts, |u| {
        u.unit_end.clone()
    })
    .unwrap();
    assert!(r.value.as_ref().is_some_and(|e| e.cut_short().is_some()));
    assert!(matches!(r.into_value(), Err(Withheld::CutShort(_))));
}

/// (d, continued) Real restored PCH snapshots without a full carried record
/// (`NOT_CARRIED` and `STRUCTURE_PREFIX`) and gap flags (`TRUNCATED`,
/// `LOC_SPACE_EXHAUSTED`, `RESTORED`) are recognized by `RecordGap`, while
/// `SHADOW_INCOMPLETE` alone is not.
#[test]
fn record_gap_recognizes_restored_prefix_and_flags() {
    let produce_snapshot = |scope: Option<PpRecordScope>| -> Vec<u8> {
        let sm = SourceManager::new();
        let interner = Interner::new();
        let engine = kiln_diag::DiagEngine::new(
            &sm,
            &kiln_diag::DiagOptions::default(),
            kiln_diag::MemorySink::new(),
        );
        let f = sm.add_virtual("pch.h", "#define PCH_M 1\n".to_owned()).unwrap();
        let mut opts = PpOptions::new(Std::Cxx20);
        if let Some(sc) = scope {
            opts.pp_record = true;
            opts.pp_record_scope = sc;
        }
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(f);
        while pp.next().kind != TokKind::Eof {}
        pp.end_main_file().unwrap();
        let mut w = kiln_snap::Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        w.into_bytes()
    };

    let restore_and_check = |bytes: &[u8], consumer_scope: PpRecordScope| -> Option<RecordGap> {
        let mut r = kiln_snap::Reader::new(bytes);
        let sm: SourceManager = r.get().unwrap();
        let interner: Interner = r.get().unwrap();
        let engine = kiln_diag::DiagEngine::new(
            &sm,
            &kiln_diag::DiagOptions::default(),
            kiln_diag::MemorySink::new(),
        );
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        opts.pp_record_scope = consumer_scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.snap_restore(&mut r).unwrap();
        pp.snap_restore_record(&mut r).unwrap();
        let main = sm.add_virtual("consumer.cpp", "int v = PCH_M;\n".to_owned()).unwrap();
        pp.enter_next_main_file(main).unwrap();
        while pp.next().kind != TokKind::Eof {}
        RecordGap::from_record(pp.record().unwrap())
    };

    // Producer with recording off -> consumer sees RESTORED(NOT_CARRIED).
    let snap_off = produce_snapshot(None);
    let gap_off = restore_and_check(&snap_off, PpRecordScope::Full)
        .expect("restored PCH without carried record must be a RecordGap");
    assert!(gap_off.restored && !gap_off.truncated && !gap_off.loc_space_exhausted);
    assert!(gap_off.restored_why.contains(RestoredWhy::NOT_CARRIED), "{gap_off:?}");

    // Producer with Structure scope -> Full consumer sees RESTORED(STRUCTURE_PREFIX).
    let snap_struct = produce_snapshot(Some(PpRecordScope::Structure));
    let gap_struct = restore_and_check(&snap_struct, PpRecordScope::Full)
        .expect("Structure prefix for Full consumer must be a RecordGap");
    assert!(gap_struct.restored);
    assert!(gap_struct.restored_why.contains(RestoredWhy::STRUCTURE_PREFIX), "{gap_struct:?}");

    // Producer with Full scope -> Full consumer sees no gap.
    let snap_full = produce_snapshot(Some(PpRecordScope::Full));
    assert_eq!(restore_and_check(&snap_full, PpRecordScope::Full), None);

    // Direct coverage of TRUNCATED, LOC_SPACE_EXHAUSTED, and SHADOW_INCOMPLETE alone.
    assert!(RecordGap::from_flags(RecordFlags::TRUNCATED, RestoredWhy::empty()).unwrap().truncated);
    assert!(
        RecordGap::from_flags(RecordFlags::LOC_SPACE_EXHAUSTED, RestoredWhy::empty())
            .unwrap()
            .loc_space_exhausted
    );
    assert_eq!(RecordGap::from_flags(RecordFlags::SHADOW_INCOMPLETE, RestoredWhy::empty()), None);
}

/// (e) Every refusal: nothing runs before refusal, closure is never called, and
/// no output file is created.
#[test]
fn refusals_before_running() {
    let s = Scratch::new("pp-refusals");
    let c_file = s.write("a.c", b"int a;\n");
    let b_file = s.write("b.c", b"int b;\n");
    let plain_s = s.write("plain.s", b"nop\n");
    let asm_s = s.write("cpp.S", b"nop\n");
    let out_file = s.path("refused_out.i");

    let never = |_: &PreprocessUnit<'_, '_>| -> u8 { panic!("closure must not be called") };

    // NotOneInput refusals.
    for cl in [
        argv(&["-E", TARGET_X86, "-o", &out_file, &plain_s]),
        argv(&["-E", TARGET_X86, "-o", &out_file, "-x", "assembler", &asm_s]),
        argv(&["-E", TARGET_X86, "-o", &out_file, "-"]),
        argv(&["-E", TARGET_X86, "-o", &out_file, &c_file, &b_file]),
        argv(&["-E", TARGET_X86, "-o", &out_file]),
    ] {
        let e = run_preprocess("kiln", &cl, FrontEndOptions::default(), never).unwrap_err();
        assert!(matches!(e, FrontEndError::NotOneInput), "{cl:?}: {e:?}");
        assert!(!Path::new(&out_file).exists(), "{cl:?}: output must not be created");
    }

    // NotPreprocess refusals (non-`-E` actions and driver probes).
    for cl in [
        argv(&["-fsyntax-only", TARGET_X86, &c_file]),
        argv(&["-c", TARGET_X86, "-o", &out_file, &c_file]),
        argv(&["-S", TARGET_X86, "-o", &out_file, &c_file]),
        argv(&[TARGET_X86, "-o", &out_file, &c_file]),
        argv(&["--precompile", TARGET_X86, &c_file]),
        argv(&["-E", "-fdump-ast", TARGET_X86, &c_file]),
        argv(&["-M", TARGET_X86, &c_file]),
        argv(&["-MM", TARGET_X86, &c_file]),
        argv(&["-E", "-M", TARGET_X86, &c_file]),
        argv(&["-E", "-MM", TARGET_X86, &c_file]),
        argv(&["--help"]),
        argv(&["-E", "--help", &c_file]),
        argv(&["-###", TARGET_X86, &c_file]),
        argv(&["-E", "-###", TARGET_X86, &c_file]),
        argv(&["--version"]),
        argv(&["-E", "--version", TARGET_X86, &c_file]),
        argv(&["-dumpmachine", TARGET_X86]),
        argv(&["-E", "-dumpmachine", TARGET_X86, &c_file]),
        argv(&["-print-resource-dir", TARGET_X86]),
        argv(&["-E", "-print-resource-dir", TARGET_X86, &c_file]),
    ] {
        let e = run_preprocess("kiln", &cl, FrontEndOptions::default(), never).unwrap_err();
        assert!(matches!(e, FrontEndError::NotPreprocess), "{cl:?}: {e:?}");
        assert!(!Path::new(&out_file).exists(), "{cl:?}: output must not be created");
    }

    // Driver-reported refusals (`-verify`, `-include-pch`, missing input) -> NotParsed.
    let missing = s.path("no_such_input.c");
    for (cl, expected_id) in [
        (argv(&["-E", TARGET_X86, "-verify", &c_file]), DiagId::drv_front_end_unsupported),
        (
            argv(&["-E", TARGET_X86, "-include-pch", &s.path("none.pch"), &c_file]),
            DiagId::drv_front_end_unsupported,
        ),
        (argv(&["-E", TARGET_X86, &missing]), DiagId::drv_no_such_file),
    ] {
        let r = run_preprocess("kiln", &cl, FrontEndOptions::default(), never).unwrap();
        assert_eq!(r.unit_end, UnitEnd::NotParsed, "{cl:?}");
        assert_eq!(r.value, None, "{cl:?}");
        assert!(r.driver_errors >= 1, "{cl:?}");
        assert_eq!(r.first_error.as_ref().and_then(|e| e.id), Some(expected_id), "{cl:?}");
        assert_eq!(r.into_value(), Err(Withheld::NotParsed), "{cl:?}");
    }
}

/// (f) Fixed-clock determinism (`SOURCE_DATE_EPOCH` and
/// `-fkiln-reproducible-time`) and panic catching (`own_thread` on and off).
#[test]
fn fixed_clock_determinism_and_panic_catching() {
    let s = Scratch::new("pp-clock-panic");
    let main = s.write("clock.c", b"const char *d = __DATE__;\nconst char *t = __TIME__;\n");

    let run_epoch = |epoch: &str| {
        let mut opts = FrontEndOptions::default();
        opts.pp_record = true;
        opts.environment = Environment::fixed([("SOURCE_DATE_EPOCH", epoch)]);
        let r = run_preprocess("kiln", &argv(&["-E", TARGET_X86, &main]), opts, |u| {
            u.macro_tokens.iter().map(|(_, sp)| sp.clone()).collect::<Vec<_>>()
        })
        .unwrap();
        assert_eq!(r.unit_end, UnitEnd::Complete, "{:?}", r.first_error);
        r.into_value().unwrap()
    };

    let e0_a = run_epoch("0");
    let e0_b = run_epoch("0");
    let e_later = run_epoch("86400000");
    assert_eq!(e0_a, e0_b, "fixed epoch must be deterministic across runs");
    assert_eq!(e0_a, vec!["\"Jan  1 1970\"", "\"00:00:00\""]);
    assert_ne!(e0_a, e_later);

    // `-fkiln-reproducible-time` produces the exact same epoch-0 spellings.
    let mut opts = FrontEndOptions::default();
    opts.pp_record = true;
    let r = run_preprocess(
        "kiln",
        &argv(&["-E", TARGET_X86, "-fkiln-reproducible-time", &main]),
        opts,
        |u| u.macro_tokens.iter().map(|(_, sp)| sp.clone()).collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(r.unit_end, UnitEnd::Complete, "{:?}", r.first_error);
    assert_eq!(r.into_value().unwrap(), e0_a);

    // Panic handling with `own_thread: true` and `own_thread: false`.
    for own_thread in [true, false] {
        let mut opts = FrontEndOptions::default();
        opts.own_thread = own_thread;
        let err = run_preprocess("kiln", &argv(&["-E", TARGET_X86, &main]), opts, |_| -> () {
            panic!("boom {own_thread}");
        })
        .unwrap_err();
        assert!(
            matches!(&err, FrontEndError::Panicked(m) if m == &format!("boom {own_thread}")),
            "own_thread={own_thread}: {err:?}"
        );
    }
}

/// Ignored output and trace flags (`-MJ`, `-ftime-trace=`, `-MMD`, `-o`) write
/// no side files at all.
#[test]
fn ignored_output_and_trace_flags_write_nothing() {
    let s = Scratch::new("pp-no-side-files");
    let main = s.write("m.c", b"#define ONE 1\nint x = ONE;\n");
    let cdb = s.path("cdb.json");
    let trace = format!("-ftime-trace={}", s.path("t.json"));
    let out = s.path("m.o");
    let cl = argv(&["-E", TARGET_X86, "-MJ", &cdb, &trace, "-MMD", "-o", &out, &main]);
    let r = run_preprocess("kiln", &cl, FrontEndOptions::default(), |u| u.tokens).unwrap();
    assert_eq!(r.unit_end, UnitEnd::Complete, "{:?}", r.first_error);
    assert_eq!((r.errors, r.warnings, r.fatal), (0, 0, false));
    assert!(r.into_value().unwrap() > 0);
    let mut entries: Vec<String> = std::fs::read_dir(&*s.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    assert_eq!(entries, vec!["m.c"]);
}

/// PCH probe: `-include p.h` next to `p.h.pch` is refused by default
/// (`pch_probe = true`) with `drv_front_end_unsupported`, and succeeds when
/// `pch_probe = false`.
#[test]
fn pch_probe_refuses_by_default_and_succeeds_when_disabled() {
    let s = Scratch::new("pp-pch-probe");
    let header = s.write("p.h", b"#define FROM_PCH_HDR 7\n");
    let pch = s.path("p.h.pch");
    let main = s.write("m.c", b"int v = FROM_PCH_HDR;\n");

    let built = Command::new(bin_for("kiln"))
        .args([TARGET_X86, "-x", "c-header", &header, "-o", &pch])
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));

    let cl = argv(&["-E", TARGET_X86, "-include", &header, &main]);
    let never = |_: &PreprocessUnit<'_, '_>| -> u8 { panic!("closure must not be called") };
    let r = run_preprocess("kiln", &cl, FrontEndOptions::default(), never).unwrap();
    assert_eq!(r.unit_end, UnitEnd::NotParsed);
    assert_eq!(r.value, None);
    assert_eq!(r.first_error.as_ref().and_then(|e| e.id), Some(DiagId::drv_front_end_unsupported));
    assert_eq!(r.into_value(), Err(Withheld::NotParsed));

    let mut no_probe = FrontEndOptions::default();
    no_probe.pch_probe = false;
    no_probe.pp_record = true;
    let r2 = run_preprocess("kiln", &cl, no_probe, |u| u.tokens).unwrap();
    assert_eq!(r2.unit_end, UnitEnd::Complete, "{:?}", r2.first_error);
    assert_eq!((r2.errors, r2.fatal), (0, false));
    assert!(r2.into_value().unwrap() > 0);
}

/// `options.working_directory` and GNU `@file` response-file handling.
#[test]
fn working_directory_and_response_files() {
    let s = Scratch::new("pp-wd-rsp");
    let main = s.write("m.c", b"#define R 3\nint r = R;\n");
    let never = |_: &PreprocessUnit<'_, '_>| -> u8 { panic!("closure must not be called") };

    // Nonexistent working_directory -> WorkingDirectory error.
    let mut bad_wd = FrontEndOptions::default();
    bad_wd.working_directory = Some(s.0.join("does_not_exist"));
    let err = run_preprocess("kiln", &argv(&["-E", TARGET_X86, &main]), bad_wd, never).unwrap_err();
    assert!(matches!(err, FrontEndError::WorkingDirectory { .. }), "{err:?}");

    // Unreadable `@dir` (a directory) and recursive `@self.rsp` -> ResponseFile error.
    std::fs::create_dir_all(s.0.join("dir")).unwrap();
    s.write("self.rsp", b"-E @self.rsp\n");
    for rsp_arg in ["@dir", "@self.rsp"] {
        let mut wd_opts = FrontEndOptions::default();
        wd_opts.working_directory = Some(s.0.to_path_buf());
        let err = run_preprocess("kiln", &argv(&[rsp_arg]), wd_opts, never).unwrap_err();
        assert!(matches!(err, FrontEndError::ResponseFile(_)), "{rsp_arg}: {err:?}");
    }

    // Readable `@args.rsp` resolved against `options.working_directory` -> Complete.
    s.write("args.rsp", format!("-E {TARGET_X86} m.c\n").as_bytes());
    let mut wd_opts = FrontEndOptions::default();
    wd_opts.working_directory = Some(s.0.to_path_buf());
    let r = run_preprocess("kiln", &argv(&["@args.rsp"]), wd_opts, |u| u.tokens).unwrap();
    assert_eq!(r.unit_end, UnitEnd::Complete, "{:?}", r.first_error);
    assert_eq!((r.errors, r.fatal), (0, false));
    assert!(r.into_value().unwrap() > 0);
}

/// A `.pcm` module-file input stops before preprocessing (`UnitEnd::NotParsed`)
/// with 0 errors and 1 `drv_preprocessed_input_unused` warning.
#[test]
fn module_file_input_is_not_parsed_with_unused_warning() {
    let s = Scratch::new("pp-pcm-input");
    let cppm = s.write("m.cppm", b"export module m;\nexport int f() { return 1; }\n");
    let pcm = s.path("m.pcm");

    let built = Command::new(bin_for("kiln++"))
        .args([TARGET_X86, "--precompile", "-std=c++20", &cppm, "-o", &pcm])
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));

    let never = |_: &PreprocessUnit<'_, '_>| -> u8 { panic!("closure must not be called") };
    let cl = argv(&["-E", TARGET_X86, "-std=c++20", &pcm]);
    let r = run_preprocess("kiln++", &cl, FrontEndOptions::default(), never).unwrap();
    assert_eq!(r.unit_end, UnitEnd::NotParsed);
    assert_eq!((r.errors, r.warnings, r.fatal), (0, 1, false));
    assert!(
        r.diagnostics.iter().any(|d| d.id == Some(DiagId::drv_preprocessed_input_unused)),
        "{:?}",
        r.diagnostics
    );
    assert_eq!(r.into_value(), Err(Withheld::NotParsed));
}
