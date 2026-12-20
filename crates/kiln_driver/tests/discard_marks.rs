//! Supported `-fkiln-discard-marks=on|off`, `FrontEndOptions::discard_marks`,
//! and the marks-off contract (`spec/ast.md` §18.14.14, `spec/driver.md`,
//! WP-5473).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::written_refs::{SpecMissFrame, SubstKeyId};
use kiln_driver::front_end::{FrontEndOptions, UnitEnd, run_front_end, run_preprocess};
use kiln_pp::DumpOptions;
use scratch::scratch;

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    let o =
        Command::new(kilnpp()).args(args).current_dir(dir).stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr,
    }
}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|&s| s.to_owned()).collect()
}

fn strip_discard_marks(dump: &str) -> String {
    let mut out = String::with_capacity(dump.len());
    for line in dump.lines() {
        if !line.contains(" discarded-only=") && !line.starts_with("census-discarded-only-") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Non-trivial C++20 unit with SFINAE-rejected template overloads and
/// constrained candidates so marks-on produces non-empty discarded-only marks.
const UNIT_WITH_DISCARDED_TRIALS: &str = r#"
struct Str {
  Str(const char *);
};
struct Meta {};

template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;

template <class F> struct result;
template <class F> using result_t = decltype(static_cast<F &>(*(F *)0)());

template <class From, class To> struct is_convertible {
  static constexpr bool value = __is_convertible_to(From, To);
};

template <class F> class fn_ref;
template <class R> class fn_ref<R()> {
public:
  template <class C, class = enable_if_t<is_convertible<result_t<C>, R>::value>>
  fn_ref(C &&) {}
};

template <class T> concept ConvertibleToStr = is_convertible<T, Str>::value;

inline void dispatch(const char *, fn_ref<Str()>) {}
inline void dispatch(const char *, fn_ref<Meta()>) {}

template <class T> requires ConvertibleToStr<T> int pick(T) { return 0; }
inline int pick(...) { return 1; }

void use_trials() {
  dispatch("a", [] { return Str("x"); });
}
int picked_meta = pick(Meta{});
int picked_str = pick(Str("y"));
"#;

#[derive(Debug, PartialEq, Eq)]
struct UnitSnapshot {
    marked_len: usize,
    any_key_marked: bool,
    any_more: bool,
    key_count: usize,
    key_details: Vec<(usize, usize, bool, u16, u16)>,
    late_charges: u64,
    late_work: u64,
    certified: Vec<bool>,
    odr_uses: Vec<Option<kiln_ast::odr_uses::OdrUse>>,
    pp_dump: String,
    dump: String,
    census: String,
}

fn run_snapshot(
    dir: &Path,
    extra_cli: &[&str],
    discard_marks: Option<bool>,
) -> (UnitSnapshot, Vec<kiln_driver::front_end::DiagRecord>) {
    let mut cl = vec!["-std=c++20", TARGET, "-fsyntax-only"];
    cl.extend_from_slice(extra_cli);
    cl.push("unit.cpp");
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.written_ref_keys = true;
    opts.odr_uses = true;
    opts.pp_record = true;
    opts.discard_marks = discard_marks;

    let report = run_front_end("kiln++", &argv(&cl), opts, |fe| {
        let refs = &fe.ast.written_refs;
        assert!(refs.subst_keys_on(), "keys should be enabled");
        let mut any_key_marked = false;
        let mut any_more = false;
        let mut key_details = Vec::new();
        for (id, _) in refs.subst_keys() {
            if !refs.subst_discard_marks(id).is_empty() {
                any_key_marked = true;
            }
            if refs.subst_discard_more(id) > 0 {
                any_more = true;
            }
            key_details.push((
                refs.subst_rows(id).len(),
                refs.subst_attempt_places(id).len(),
                refs.subst_fail(id).is_some(),
                refs.subst_misses(id),
                refs.subst_foreign(id),
            ));
        }
        let odr_uses = (1..=fe.ast.decls.len())
            .map(|i| fe.ast.odr_use(kiln_ast::ids::DeclId::new(u32::try_from(i).unwrap())))
            .collect();
        let pp_dump = fe.pp.record().expect("pp_record enabled").dump_with(
            fe.sm,
            fe.interner,
            &[],
            DumpOptions::default(),
        );
        UnitSnapshot {
            marked_len: refs.subst_discard_marked_len(),
            any_key_marked,
            any_more,
            key_count: refs.subst_key_len(),
            key_details,
            late_charges: refs.subst_late_charges(),
            late_work: refs.subst_late_work(),
            certified: refs.subst_certified(fe.ast),
            odr_uses,
            pp_dump,
            dump: refs.dump(fe.ast, fe.sm, fe.main_file),
            census: refs.dump_census(fe.ast),
        }
    })
    .unwrap();
    assert_eq!(report.unit_end, UnitEnd::Complete, "{:?}", report.first_error);
    assert_eq!((report.errors, report.warnings), (0, 0), "{:?}", report.diagnostics);
    let diags = report.diagnostics.clone();
    (report.into_value().unwrap(), diags)
}

#[test]
fn front_end_option_precedence_and_cli_parsing() {
    assert_eq!(FrontEndOptions::default().discard_marks, None);

    let dir = scratch("dm-precedence");
    std::fs::write(dir.join("unit.cpp"), UNIT_WITH_DISCARDED_TRIALS).unwrap();

    // Baseline: None follows CLI (default on when keys are recorded).
    let (on_default, diags_on) = run_snapshot(&dir, &[], None);
    assert!(on_default.marked_len > 0, "expected non-empty marks when on:\n{}", on_default.dump);
    assert!(on_default.any_key_marked);
    assert!(on_default.dump.contains(" discarded-only="));

    // Some(false) overrides absent CLI flag and explicit =on.
    let (off_opt, diags_off) = run_snapshot(&dir, &[], Some(false));
    let (off_over_on, _) = run_snapshot(&dir, &["-fkiln-discard-marks=on"], Some(false));
    for off in [&off_opt, &off_over_on] {
        assert_eq!(off.marked_len, 0);
        assert!(!off.any_key_marked);
        assert!(!off.any_more);
        assert!(!off.dump.contains(" discarded-only="));
    }

    // Some(true) overrides CLI =off.
    let (on_over_off, _) = run_snapshot(&dir, &["-fkiln-discard-marks=off"], Some(true));
    assert_eq!(on_over_off.marked_len, on_default.marked_len);
    assert_eq!(on_over_off.dump, on_default.dump);

    // Explicit Some(_) also replaces the hidden two-pass switches
    // (`-fkiln-discard-trials-log=` and `-fkiln-discard-trials-skip=`).
    let log_off = dir.join("trials-overridden-off.log");
    let log_on = dir.join("trials-overridden-on.log");
    let log_none = dir.join("trials-followed.log");
    let flag_log_off = format!("-fkiln-discard-trials-log={}", log_off.display());
    let flag_log_on = format!("-fkiln-discard-trials-log={}", log_on.display());
    let flag_log_none = format!("-fkiln-discard-trials-log={}", log_none.display());
    let (off_over_log, _) = run_snapshot(&dir, &[&flag_log_off], Some(false));
    let (on_over_log, _) = run_snapshot(&dir, &[&flag_log_on], Some(true));
    let (_none_over_log, _) = run_snapshot(&dir, &[&flag_log_none], None);
    assert_eq!(off_over_log.marked_len, 0);
    assert_eq!(off_over_log.dump, off_opt.dump);
    assert!(!log_off.exists(), "Some(false) must replace -fkiln-discard-trials-log=");
    assert_eq!(on_over_log.marked_len, on_default.marked_len);
    assert_eq!(on_over_log.dump, on_default.dump);
    assert!(!log_on.exists(), "Some(true) must replace -fkiln-discard-trials-log=");
    assert!(log_none.exists(), "None must preserve -fkiln-discard-trials-log=");
    let missing_skip = format!("-fkiln-discard-trials-skip={}", dir.join("no-such.log").display());
    let (off_over_skip, _) = run_snapshot(&dir, &[&missing_skip], Some(false));
    let (on_over_skip, _) = run_snapshot(&dir, &[&missing_skip], Some(true));
    assert_eq!(off_over_skip.marked_len, 0);
    assert_eq!(on_over_skip.marked_len, on_default.marked_len);

    // None follows CLI: =off, =on, and last-one-wins both ways.
    let (cli_off, _) = run_snapshot(&dir, &["-fkiln-discard-marks=off"], None);
    let (cli_on, _) = run_snapshot(&dir, &["-fkiln-discard-marks=on"], None);
    let (cli_off_then_on, _) =
        run_snapshot(&dir, &["-fkiln-discard-marks=off", "-fkiln-discard-marks=on"], None);
    let (cli_on_then_off, _) =
        run_snapshot(&dir, &["-fkiln-discard-marks=on", "-fkiln-discard-marks=off"], None);

    assert_eq!(cli_off.marked_len, 0);
    assert_eq!(cli_on_then_off.marked_len, 0);
    assert_eq!(cli_on.marked_len, on_default.marked_len);
    assert_eq!(cli_off_then_on.marked_len, on_default.marked_len);
    assert_eq!(cli_on.dump, on_default.dump);
    assert_eq!(cli_off_then_on.dump, on_default.dump);
    assert_eq!(cli_off.dump, off_opt.dump);
    assert_eq!(cli_on_then_off.dump, off_opt.dump);

    // Full marks-on vs marks-off invariance: keys, rows, attempts, charges,
    // certification, odr-use records, pp records, diagnostics, and dumps
    // (minus discarded-only lines).
    assert_eq!(on_default.key_count, off_opt.key_count);
    assert_eq!(on_default.key_details, off_opt.key_details);
    assert_eq!(on_default.late_charges, off_opt.late_charges);
    assert_eq!(on_default.late_work, off_opt.late_work);
    assert_eq!(on_default.certified, off_opt.certified);
    assert_eq!(on_default.odr_uses, off_opt.odr_uses);
    assert_eq!(on_default.pp_dump, off_opt.pp_dump);
    assert_eq!(diags_on, diags_off);
    assert_eq!(strip_discard_marks(&on_default.dump), off_opt.dump);
    assert_eq!(strip_discard_marks(&on_default.census), strip_discard_marks(&off_opt.census));

    // Invalid value is still diagnosed.
    let mut bad_opts = FrontEndOptions::default();
    bad_opts.working_directory = Some(dir.to_path_buf());
    let bad = run_front_end(
        "kiln++",
        &argv(&["-std=c++20", TARGET, "-fsyntax-only", "-fkiln-discard-marks=bogus", "unit.cpp"]),
        bad_opts,
        |_| (),
    )
    .unwrap();
    assert!(bad.driver_errors > 0, "expected invalid flag value error");
    let first = bad.first_error.expect("expected first_error for invalid flag value");
    assert!(first.message.contains("invalid value"), "unexpected message: {}", first.message);

    // `-fkiln-discard-marks=off` without `-fkiln-written-ref-keys`: no effect,
    // no diagnostic (both library entry and CLI).
    let mut no_keys_opts = FrontEndOptions::default();
    no_keys_opts.working_directory = Some(dir.to_path_buf());
    no_keys_opts.discard_marks = Some(false);
    let no_keys = run_front_end(
        "kiln++",
        &argv(&["-std=c++20", TARGET, "-fsyntax-only", "-fkiln-discard-marks=off", "unit.cpp"]),
        no_keys_opts,
        |fe| (!fe.ast.written_refs.subst_keys_on(), fe.ast.written_refs.subst_discard_marked_len()),
    )
    .unwrap();
    assert_eq!(no_keys.unit_end, UnitEnd::Complete);
    assert_eq!((no_keys.errors, no_keys.warnings), (0, 0), "{:?}", no_keys.diagnostics);
    assert!(no_keys.diagnostics.is_empty(), "{:?}", no_keys.diagnostics);
    assert_eq!(no_keys.into_value().unwrap(), (true, 0));

    let cli_no_keys = kiln(
        &dir,
        &["-std=c++20", TARGET, "-fsyntax-only", "-fkiln-discard-marks=off", "unit.cpp"],
    );
    assert_eq!(cli_no_keys.code, 0, "{}", cli_no_keys.stderr);
    assert_eq!(cli_no_keys.stderr, "", "expected zero diagnostics without -fkiln-written-ref-keys");
}

#[test]
fn run_preprocess_ignores_discard_marks_option() {
    let dir = scratch("dm-preprocess");
    std::fs::write(dir.join("p.cpp"), "#define VAL 42\nint x = VAL;\n").unwrap();

    let run = |discard_marks| {
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(dir.to_path_buf());
        opts.pp_record = true;
        opts.discard_marks = discard_marks;
        let report =
            run_preprocess("kiln++", &argv(&["-E", "-std=c++20", TARGET, "p.cpp"]), opts, |u| {
                u.pp.record().unwrap().dump_with(
                    u.sm,
                    u.interner,
                    u.macro_tokens,
                    DumpOptions::default(),
                )
            })
            .unwrap();
        assert_eq!(report.unit_end, UnitEnd::Complete, "{:?}", report.first_error);
        assert_eq!((report.errors, report.warnings), (0, 0), "{:?}", report.diagnostics);
        report.into_value().unwrap()
    };

    let base = run(None);
    assert_eq!(run(Some(false)), base);
    assert_eq!(run(Some(true)), base);
}

#[test]
fn help_lists_discard_marks_and_hides_trial_log_switches() {
    let dir = scratch("dm-help");
    let out = kiln(&dir, &["--help"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stdout.contains("-fkiln-discard-marks=<on|off>"),
        "--help must list -fkiln-discard-marks=<on|off>"
    );
    assert!(
        !out.stdout.contains("-fkiln-discard-trials-log"),
        "--help must not list hidden -fkiln-discard-trials-log"
    );
    assert!(
        !out.stdout.contains("-fkiln-discard-trials-skip"),
        "--help must not list hidden -fkiln-discard-trials-skip"
    );
}

/// Contract (a): `spec_misses` and their `SpecMissFrame` classes
/// (`Instantiation`, `CommittedRepeat`, and `DiscardedNoKey` included) are
/// identical frame-by-frame with marks on vs marks off.
#[test]
fn spec_misses_frame_by_frame_equal_marks_on_vs_off() {
    let src = format!(
        r"{UNIT_WITH_DISCARDED_TRIALS}
// Instantiation miss:
struct S {{ struct X {{ int m; }}; }};
template <class T> inline int inst_body(T) {{
  auto l = [] {{ return requires(typename T::X p) {{ p.m; }}; }};
  typename T::X o{{}};
  return l() + o.m;
}}
inline int r_inst = inst_body(S{{}});

// CommittedRepeat miss:
namespace rep_ns {{ struct Tag {{}}; }}
template <class T>
auto rep_probe(T t) -> decltype(first_fn(t), second_fn(t), 0) {{ return 1; }}
inline int rep_probe(...) {{ return 0; }}
inline int r_rep_a = rep_probe(rep_ns::Tag{{}});
namespace rep_ns {{ int first_fn(Tag); }}
inline int r_rep_b = rep_probe(rep_ns::Tag{{}});

// DiscardedNoKey miss (even with written_ref_keys on, via unkeyable lambda arg):
struct DnkTag {{}};
template <class T, class L = decltype([]{{}})>
auto dnk_miss_fn(int) -> typename T::missing;
template <class T> long dnk_miss_fn(...);
inline int r_dnk = sizeof(dnk_miss_fn<DnkTag>(0));
"
    );

    let dir = scratch("dm-spec-misses");
    std::fs::write(dir.join("misses.cpp"), src).unwrap();

    let run = |discard_marks: bool| {
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(dir.to_path_buf());
        opts.written_ref_keys = true;
        opts.discard_marks = Some(discard_marks);
        let report = run_front_end(
            "kiln++",
            &argv(&["-std=c++20", TARGET, "-fsyntax-only", "misses.cpp"]),
            opts,
            |fe| {
                let refs = &fe.ast.written_refs;
                let misses = refs.spec_misses().to_vec();
                let miss_lines: Vec<String> = refs
                    .dump(fe.ast, fe.sm, fe.main_file)
                    .lines()
                    .filter(|l| l.starts_with("spec-miss "))
                    .map(str::to_owned)
                    .collect();
                (refs.subst_discard_marked_len(), misses, miss_lines)
            },
        )
        .unwrap();
        assert_eq!(report.unit_end, UnitEnd::Complete, "{:?}", report.first_error);
        assert_eq!((report.errors, report.warnings), (0, 0), "{:?}", report.diagnostics);
        report.into_value().unwrap()
    };

    let (marks_on_len, misses_on, lines_on) = run(true);
    let (marks_off_len, misses_off, lines_off) = run(false);

    assert!(marks_on_len > 0, "expected marks-on to have discarded-only marks");
    assert_eq!(marks_off_len, 0, "expected marks-off to have zero marks");

    // Non-vacuity: all three SpecMissFrame classes must actually be present.
    assert!(
        misses_on.iter().any(|m| m.frame == SpecMissFrame::Instantiation),
        "missing Instantiation miss:\n{lines_on:#?}"
    );
    assert!(
        misses_on.iter().any(|m| m.frame == SpecMissFrame::CommittedRepeat),
        "missing CommittedRepeat miss:\n{lines_on:#?}"
    );
    assert!(
        misses_on.iter().any(|m| m.frame == SpecMissFrame::DiscardedNoKey),
        "missing DiscardedNoKey miss:\n{lines_on:#?}"
    );

    // Frame-by-frame equality (and dump equality).
    assert_eq!(misses_on, misses_off, "spec_misses must be identical with marks on vs off");
    assert_eq!(lines_on, lines_off, "spec-miss dump lines must be identical with marks on vs off");
}

const PCH_PREFIX: &str = r#"
struct Str {
  Str(const char *);
};
struct Meta {};

template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;

template <class F> using result_t = decltype(static_cast<F &>(*(F *)0)());

template <class From, class To> struct is_convertible {
  static constexpr bool value = __is_convertible_to(From, To);
};

template <class F> class fn_ref;
template <class R> class fn_ref<R()> {
public:
  template <class C, class = enable_if_t<is_convertible<result_t<C>, R>::value>>
  fn_ref(C &&) {}
};

inline void begin(const char *, fn_ref<Str()>) {}
inline void begin(const char *, fn_ref<Meta()>) {}
inline void prefix_call() { begin("p", [] { return Str("p"); }); }
"#;

const PCH_UNIT: &str = r#"
void unit_call() { begin("u", [] { return Meta{}; }); }
"#;

/// Contract (b): with marks off, a PCH-restored run and a textual `-include`
/// run produce byte-identical key dumps (whereas with marks on, they differ
/// only by the discarded-only marks a snapshot does not carry).
#[test]
fn pch_restored_equals_textual_include_byte_for_byte_with_marks_off() {
    let dir = scratch("dm-pch-textual");
    std::fs::write(dir.join("h.hpp"), PCH_PREFIX).unwrap();
    std::fs::write(dir.join("u.cpp"), PCH_UNIT).unwrap();

    let built = kiln(
        &dir,
        &[
            "-std=c++20",
            TARGET,
            "-fkiln-pch-snapshot",
            "-fkiln-written-ref-keys",
            "-x",
            "c++-header",
            "h.hpp",
            "-o",
            "h.pch",
        ],
    );
    assert_eq!(built.code, 0, "{}", built.stderr);

    // Non-vacuity with marks ON: textual `-include` carries prefix discarded-only
    // marks that the restored snapshot does not, so the two dumps differ.
    let on_textual = kiln(
        &dir,
        &[
            "-std=c++20",
            TARGET,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-discard-marks=on",
            "-fkiln-dump-written-refs",
            "-include",
            "h.hpp",
            "u.cpp",
        ],
    );
    assert_eq!(on_textual.code, 0, "{}", on_textual.stderr);
    let on_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            TARGET,
            "-fsyntax-only",
            "-fkiln-pch-snapshot=load",
            "-fkiln-written-ref-keys",
            "-fkiln-discard-marks=on",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u.cpp",
        ],
    );
    assert_eq!(on_pch.code, 0, "{}", on_pch.stderr);
    assert!(on_textual.stdout.contains(" discarded-only="));
    assert_ne!(
        on_textual.stdout, on_pch.stdout,
        "expected marks-on textual vs PCH dumps to differ on prefix discarded-only marks"
    );
    assert_eq!(
        strip_discard_marks(&on_textual.stdout),
        strip_discard_marks(&on_pch.stdout),
        "marks-on textual vs PCH must differ only in discarded-only marks"
    );

    // With marks OFF: PCH-restored and textual `-include` are byte-identical.
    let off_textual = kiln(
        &dir,
        &[
            "-std=c++20",
            TARGET,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-discard-marks=off",
            "-fkiln-dump-written-refs",
            "-include",
            "h.hpp",
            "u.cpp",
        ],
    );
    assert_eq!(off_textual.code, 0, "{}", off_textual.stderr);
    assert_eq!(off_textual.stderr, "");
    let off_pch = kiln(
        &dir,
        &[
            "-std=c++20",
            TARGET,
            "-fsyntax-only",
            "-fkiln-pch-snapshot=load",
            "-fkiln-written-ref-keys",
            "-fkiln-discard-marks=off",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.pch",
            "u.cpp",
        ],
    );
    assert_eq!(off_pch.code, 0, "{}", off_pch.stderr);
    assert_eq!(off_pch.stderr, "");
    assert!(!off_pch.stdout.contains(" discarded-only="));
    assert_eq!(
        off_pch.stdout, off_textual.stdout,
        "PCH-restored and textual -include dumps must be byte-identical with marks off"
    );
}

/// Contract (c) for PCH snapshots: built with marks on and consumed with marks
/// off, and built with marks off and consumed with marks on — no refusal, no
/// warning, identical rows.
#[test]
fn pch_snapshot_cross_consumption_both_ways() {
    let dir = scratch("dm-pch-cross");
    std::fs::write(dir.join("h.hpp"), PCH_PREFIX).unwrap();
    std::fs::write(dir.join("u.cpp"), PCH_UNIT).unwrap();

    for (flag, out_name) in
        [("-fkiln-discard-marks=on", "on.pch"), ("-fkiln-discard-marks=off", "off.pch")]
    {
        let built = kiln(
            &dir,
            &[
                "-std=c++20",
                TARGET,
                "-Wpch-snapshot-unused",
                "-fkiln-pch-snapshot",
                "-fkiln-written-ref-keys",
                flag,
                "-x",
                "c++-header",
                "h.hpp",
                "-o",
                out_name,
            ],
        );
        assert_eq!(built.code, 0, "build {out_name}:\n{}", built.stderr);
        assert_eq!(built.stderr, "", "build {out_name} unexpected warnings");
    }

    let consume = |pch: &str, flag: &str, verbose: bool| {
        let mut args = vec![
            "-std=c++20",
            TARGET,
            "-fsyntax-only",
            "-Wpch-snapshot-unused",
            "-fkiln-pch-snapshot=load",
            "-fkiln-written-ref-keys",
            flag,
            "-fkiln-dump-written-refs",
            "-include-pch",
            pch,
            "u.cpp",
        ];
        if verbose {
            args.push("-v");
        }
        kiln(&dir, &args)
    };

    // Built ON -> consumed OFF vs built OFF -> consumed OFF.
    let on_to_off = consume("on.pch", "-fkiln-discard-marks=off", false);
    let off_to_off = consume("off.pch", "-fkiln-discard-marks=off", false);
    assert_eq!(on_to_off.code, 0, "{}", on_to_off.stderr);
    assert_eq!(off_to_off.code, 0, "{}", off_to_off.stderr);
    assert_eq!(on_to_off.stderr, "", "on->off must emit no refusal or warning");
    assert_eq!(off_to_off.stderr, "", "off->off must emit no refusal or warning");
    assert!(!on_to_off.stdout.contains(" discarded-only="));
    assert_eq!(on_to_off.stdout, off_to_off.stdout);

    let on_to_off_v = consume("on.pch", "-fkiln-discard-marks=off", true);
    assert_eq!(on_to_off_v.code, 0, "{}", on_to_off_v.stderr);
    assert!(
        on_to_off_v.stderr.contains("matches; restoring it"),
        "expected snapshot restore on->off:\n{}",
        on_to_off_v.stderr
    );

    // Built OFF -> consumed ON vs built ON -> consumed ON.
    let off_to_on = consume("off.pch", "-fkiln-discard-marks=on", false);
    let on_to_on = consume("on.pch", "-fkiln-discard-marks=on", false);
    assert_eq!(off_to_on.code, 0, "{}", off_to_on.stderr);
    assert_eq!(on_to_on.code, 0, "{}", on_to_on.stderr);
    assert_eq!(off_to_on.stderr, "", "off->on must emit no refusal or warning");
    assert_eq!(on_to_on.stderr, "", "on->on must emit no refusal or warning");
    assert!(
        off_to_on.stdout.contains(" discarded-only="),
        "consumer's own discarded trial should be marked when marks=on:\n{}",
        off_to_on.stdout
    );
    assert_eq!(off_to_on.stdout, on_to_on.stdout);

    let off_to_on_v = consume("off.pch", "-fkiln-discard-marks=on", true);
    assert_eq!(off_to_on_v.code, 0, "{}", off_to_on_v.stderr);
    assert!(
        off_to_on_v.stderr.contains("matches; restoring it"),
        "expected snapshot restore off->on:\n{}",
        off_to_on_v.stderr
    );
}

const MOD_UNIT: &str = r"
export module dm_cross;
export namespace sm {
struct S { using type = int; };
template <class T, class U, class = void> struct W { static const int v = 0; };
template <class T> struct W<T, int *, typename T::type> { static const int v = 2; };
inline int k(const W<S, int *, int> &) { return 1; }
inline int k(...) { return 0; }
inline int in_unit() { return k(S{}); }
} // namespace sm
";

const MOD_IMPORTER: &str = r"
import dm_cross;
struct LocalTag { using type = long; };
template <class T, class = void> struct LocalW { static const int v = 0; };
template <class T> struct LocalW<T, typename T::type> { static const int v = 1; };
inline int local_k(const LocalW<LocalTag, long> &) { return 1; }
inline int local_k(...) { return 0; }
int imported_val = sm::in_unit() + local_k(LocalTag{});
";

fn consume_module_via_front_end(dir: &Path, pcm: &str, discard_marks: bool) -> (usize, String) {
    let map = format!("-fmodule-file=dm_cross={pcm}");
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.written_ref_keys = true;
    opts.discard_marks = Some(discard_marks);
    let report = run_front_end(
        "kiln++",
        &argv(&["-std=c++20", TARGET, "-fsyntax-only", "-fkiln-bmi-image", &map, "imp.cpp"]),
        opts,
        |fe| {
            let refs = &fe.ast.written_refs;
            let marked: Vec<SubstKeyId> = refs
                .subst_keys()
                .filter(|&(id, _)| !refs.subst_discard_marks(id).is_empty())
                .map(|(id, _)| id)
                .collect();
            (marked.len(), refs.dump(fe.ast, fe.sm, fe.main_file))
        },
    )
    .unwrap();
    assert_eq!(report.unit_end, UnitEnd::Complete, "{:?}", report.first_error);
    assert_eq!((report.errors, report.warnings), (0, 0), "{:?}", report.diagnostics);
    report.into_value().unwrap()
}

/// Contract (c) for module declaration images: built with marks on and
/// consumed with marks off, and built with marks off and consumed with marks
/// on — no refusal, no warning, identical rows (tested via both CLI and
/// `run_front_end`).
#[test]
fn module_image_cross_consumption_both_ways() {
    let dir = scratch("dm-bmi-cross");
    std::fs::write(dir.join("dm_cross.cppm"), MOD_UNIT).unwrap();
    std::fs::write(dir.join("imp.cpp"), MOD_IMPORTER).unwrap();

    for (flag, pcm) in
        [("-fkiln-discard-marks=on", "on.pcm"), ("-fkiln-discard-marks=off", "off.pcm")]
    {
        let built = kiln(
            &dir,
            &[
                "-std=c++20",
                TARGET,
                "-v",
                "-fkiln-bmi-image",
                "--precompile",
                "-fkiln-written-ref-keys",
                flag,
                "-x",
                "c++-module",
                "dm_cross.cppm",
                "-o",
                pcm,
            ],
        );
        assert_eq!(built.code, 0, "build {pcm}:\n{}", built.stderr);
        assert!(
            built.stderr.contains("with a declaration image"),
            "expected declaration image in {pcm}:\n{}",
            built.stderr
        );
    }

    let consume_cli = |pcm: &str, flag: &str, verbose: bool| {
        let map = format!("-fmodule-file=dm_cross={pcm}");
        let mut args = vec![
            "-std=c++20",
            TARGET,
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-written-ref-keys",
            flag,
            "-fkiln-dump-written-refs",
            &map,
            "imp.cpp",
        ];
        if verbose {
            args.push("-v");
        }
        kiln(&dir, &args)
    };

    // Built ON -> consumed OFF vs built OFF -> consumed OFF.
    let on_to_off = consume_cli("on.pcm", "-fkiln-discard-marks=off", false);
    let off_to_off = consume_cli("off.pcm", "-fkiln-discard-marks=off", false);
    assert_eq!(on_to_off.code, 0, "{}", on_to_off.stderr);
    assert_eq!(off_to_off.code, 0, "{}", off_to_off.stderr);
    assert_eq!(on_to_off.stderr, "", "on->off module import must emit no warning");
    assert_eq!(off_to_off.stderr, "", "off->off module import must emit no warning");
    assert!(!on_to_off.stdout.contains(" discarded-only="));
    assert_eq!(on_to_off.stdout, off_to_off.stdout);

    let on_to_off_v = consume_cli("on.pcm", "-fkiln-discard-marks=off", true);
    assert_eq!(on_to_off_v.code, 0, "{}", on_to_off_v.stderr);
    assert!(
        on_to_off_v.stderr.contains("imported 'dm_cross' from its declaration image"),
        "expected declaration image import on->off:\n{}",
        on_to_off_v.stderr
    );

    // Built OFF -> consumed ON vs built ON -> consumed ON.
    let off_to_on = consume_cli("off.pcm", "-fkiln-discard-marks=on", false);
    let on_to_on = consume_cli("on.pcm", "-fkiln-discard-marks=on", false);
    assert_eq!(off_to_on.code, 0, "{}", off_to_on.stderr);
    assert_eq!(on_to_on.code, 0, "{}", on_to_on.stderr);
    assert_eq!(off_to_on.stderr, "", "off->on module import must emit no warning");
    assert_eq!(on_to_on.stderr, "", "on->on module import must emit no warning");
    assert!(
        off_to_on.stdout.contains(" discarded-only="),
        "importer's own discarded trial should be marked when marks=on:\n{}",
        off_to_on.stdout
    );
    assert_eq!(off_to_on.stdout, on_to_on.stdout);

    let off_to_on_v = consume_cli("off.pcm", "-fkiln-discard-marks=on", true);
    assert_eq!(off_to_on_v.code, 0, "{}", off_to_on_v.stderr);
    assert!(
        off_to_on_v.stderr.contains("imported 'dm_cross' from its declaration image"),
        "expected declaration image import off->on:\n{}",
        off_to_on_v.stderr
    );

    // Same cross-consumption through `run_front_end` with `FrontEndOptions::discard_marks`.
    let (fe_on_off_len, fe_on_off_dump) = consume_module_via_front_end(&dir, "on.pcm", false);
    let (fe_off_off_len, fe_off_off_dump) = consume_module_via_front_end(&dir, "off.pcm", false);
    assert_eq!(fe_on_off_len, 0);
    assert_eq!(fe_off_off_len, 0);
    assert_eq!(fe_on_off_dump, fe_off_off_dump);
    assert_eq!(fe_on_off_dump, on_to_off.stdout);

    let (fe_off_on_len, fe_off_on_dump) = consume_module_via_front_end(&dir, "off.pcm", true);
    let (fe_on_on_len, fe_on_on_dump) = consume_module_via_front_end(&dir, "on.pcm", true);
    assert!(fe_off_on_len > 0);
    assert_eq!(fe_off_on_len, fe_on_on_len);
    assert_eq!(fe_off_on_dump, fe_on_on_dump);
    assert_eq!(fe_off_on_dump, off_to_on.stdout);
}
