//! Runner-level tests: CLI parsing, and end-to-end runs with clang over the
//! seed corpus and the self-test fixtures in `xtask/fixtures/`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::directives::{self, Expect, StdoutExpect};
use super::runner::Status;
use super::*;

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn cli_parsing() {
    let o = parse_args(strings(&[
        "--compiler=clang++-19",
        "--filter",
        "lex",
        "-j",
        "3",
        "--update",
        "-v",
        "--timeout",
        "2.5",
        "--slow-threshold",
        "12.5",
        "--oracle",
        "clang++",
        "--gcc=/opt/g++",
        "--external",
        "/x/corpus",
        "--no-oracle",
        "--no-gcc",
        "--pp-compare=text",
        "--mem-limit",
        "512",
        "--report-parity",
        "docs/status/pp-parity.md",
        "tests/a",
        "b.cpp",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        o,
        Options {
            compiler: Some("clang++-19".into()),
            oracle: Some("clang++".into()),
            gcc: Some("/opt/g++".into()),
            no_gcc: true,
            no_oracle: true,
            meta_header: false,
            external: Some("/x/corpus".into()),
            filter: Some("lex".into()),
            shard: None,
            update: true,
            jobs: Some(3),
            run_timeout: Duration::from_millis(2500),
            slow_threshold: Some(Duration::from_millis(12500)),
            mem_limit_mib: 512,
            verbose: true,
            pp_compare: Some(PpCompare::Text),
            report_parity: Some("docs/status/pp-parity.md".into()),
            paths: vec!["tests/a".into(), "b.cpp".into()],
            toolchain: None,
            require_gcc: false,
            require_debuggers: false,
            require_sanitizer_runtime: false,
            debug_sweep: false,
            written_ref_keys_sweep: false,
            bmi_kind: None,
            bmi_image: false,
            pch_diff: None,
            pch_require_restore: false,
            pch_synthetic: false,
            pch_extra_dir: false,
        }
    );
    assert_eq!(parse_args(strings(&["--help"])).unwrap(), None);
    assert_eq!(parse_args(Vec::new()).unwrap().unwrap(), Options::default());
    assert_eq!(Options::default().mem_limit_mib, 8192, "the cap is on by default");
    assert_eq!(
        Options::default().slow_threshold,
        Some(Duration::from_secs(30)),
        "slow-test reporting defaults to 30s"
    );
    assert_eq!(parse_args(strings(&["--mem-limit=0"])).unwrap().unwrap().mem_limit_mib, 0);
    assert_eq!(parse_args(strings(&["--slow-threshold=0"])).unwrap().unwrap().slow_threshold, None);
    for bad in [
        &["--jobs", "0"][..],
        &["--compiler"],
        &["--bogus"],
        &["--update=1"],
        &["--timeout", "-1"],
        &["--slow-threshold", "-1"],
        &["--slow-threshold", "NaN"],
        &["--slow-threshold"],
        &["--pp-compare", "bytes"],
        &["--mem-limit", "-1"],
        &["--mem-limit", "8G"],
        &["--mem-limit"],
    ] {
        assert!(parse_args(strings(bad)).is_err(), "{bad:?} should be rejected");
    }
}

#[test]
fn json_field_extraction() {
    let j = r#"{"packages":[],"target_directory":"/a/b \"c\"\\d\u0041","version":1}"#;
    assert_eq!(json_string_field(j, "target_directory").as_deref(), Some("/a/b \"c\"\\dA"));
    assert_eq!(json_string_field(j, "missing"), None);
}

/// The end-to-end tests need clang 19 (the default oracle and the compiler
/// the fixtures are written for); without it they are skipped with a note.
fn have_clang() -> bool {
    let ok = detect_kind(Path::new("clang++-19")).is_ok();
    if !ok {
        eprintln!("clang++-19 not installed; skipping an end-to-end harness test");
    }
    ok
}

/// clang 19 as both the compiler and the oracle: the fixtures' expected
/// messages name `clang++-19`, whatever the default `KILN_ORACLE` is. The
/// toolchain (`requires: llvm`) is release 19's too, so these tests do not
/// read `KILN_ORACLE` and `ci --oracle-only` need not rerun them
/// (spec/harness.md "CI").
fn clang_opts(paths: &[PathBuf]) -> Options {
    Options {
        compiler: Some("clang++-19".into()),
        oracle: Some("clang++-19".into()),
        toolchain: Some(crate::oracle::Oracle { version: 19 }),
        jobs: Some(2),
        paths: paths.to_vec(),
        ..Options::default()
    }
}

fn report(results: &[TestResult]) -> String {
    results.iter().map(|r| report::format_result(r, true)).collect()
}

/// The hand-written corpus: the default roots without the generated
/// header corpus under `tests/differential/pp` (`cargo xtask gen-pp-corpus`;
/// `xtask ci` runs it) but with the hand-written `pp/torture`.
fn seed_roots(root: &Path) -> Vec<PathBuf> {
    let mut roots = vec![root.join("tests/c"), root.join("tests/conformance")];
    if let Ok(dir) = std::fs::read_dir(root.join("tests/differential")) {
        let mut subdirs: Vec<PathBuf> = dir
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "pp"))
            .collect();
        subdirs.sort();
        roots.extend(subdirs);
    }
    roots.push(root.join("tests/differential/pp/torture"));
    roots.push(root.join("tests/stress"));
    roots.retain(|p| p.is_dir());
    roots
}

/// The seed corpus is self-validating: it must pass with clang 19. The run
/// is most of this binary's time, so it uses every CPU rather than
/// `clang_opts`' two jobs.
#[test]
fn seed_corpus_passes_with_clang() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let opts = Options { jobs: None, ..clang_opts(&seed_roots(&root)) };
    let results = execute(&opts).expect("runner infrastructure works");
    let all = report(&results);
    assert!(results.iter().all(|r| !r.status.is_failure()), "{all}");
    let counts = report::Counts::of(&results);
    assert!(counts.get(Status::Pass) >= 6, "{all}");
    assert!(counts.get(Status::XFail) >= 1, "{all}");
    assert!(counts.get(Status::Skip) >= 2, "{all}");
}

/// The seed corpus exercises every directive, so it keeps demonstrating
/// the format (static: it needs no compiler).
#[test]
fn seed_corpus_exercises_every_directive() {
    let root = repo_root();
    let cases = discover::discover(&root, &seed_roots(&root), None).unwrap();
    let mut seen = BTreeSet::new();
    for c in &cases {
        // Lossy, as the runner reads tests: a lexer test may hold bytes
        // that are not UTF-8 (lex.phases/invalid-utf8-in-comment-*).
        let src = String::from_utf8_lossy(&std::fs::read(&c.path).unwrap()).into_owned();
        let s = directives::parse(&src, c.lang).unwrap();
        seen.insert(s.expect.as_str().to_owned());
        let mut flag = |cond: bool, name: &str| _ = cond && seen.insert(name.to_owned());
        flag(src.contains("//@ std:"), "std");
        flag(!s.args.is_empty(), "args");
        flag(s.diags.iter().any(|d| d.severity == directives::Severity::Note), "diag-note");
        flag(!s.diags.is_empty(), "diag");
        flag(s.diags.iter().any(|d| d.clang_dup), "diag-dup");
        flag(s.strict_diags, "strict-diags");
        flag(matches!(s.stdout, Some(StdoutExpect::Inline(_))), "stdout");
        flag(matches!(s.stdout, Some(StdoutExpect::File(_))), "stdout-file");
        flag(s.exit.is_some(), "exit");
        flag(!s.run_args.is_empty(), "run-args");
        flag(matches!(s.stdin, Some(directives::StdinInput::Inline(_))), "run-stdin");
        flag(matches!(s.stdin, Some(directives::StdinInput::File(_))), "run-stdin-file");
        flag(!s.env.is_empty(), "env");
        flag(src.contains("//@ oracle:"), "oracle");
        flag(!s.oven.is_empty(), "oven");
        flag(!s.skip.is_empty(), "skip");
        flag(!s.xfail.is_empty(), "xfail");
        flag(
            s.expect == Expect::Pp
                && c.path
                    .with_extension(format!(
                        "{}.expected",
                        c.path.extension().unwrap().to_string_lossy()
                    ))
                    .is_file(),
            "pp-expected",
        );
        flag(c.is_header, "header-test");
        flag(src.contains("//@ pp-compare:"), "pp-compare");
        flag(s.pp_linemarkers, "pp-linemarkers");
        flag(s.args.iter().any(|a| a.contains("%{")), "placeholder");
        flag(c.lang == directives::Lang::C, "c-test");
        flag(s.ast_filter.is_some(), "ast-filter");
        flag(s.ast_implicit, "ast-implicit");
        flag(s.inst_report.is_some(), "inst-report");
        flag(s.written_refs.is_some(), "written-refs");
        flag(s.decl_extents.is_some(), "decl-extents");
        flag(s.fn_names.is_some(), "fn-names");
        flag(s.odr_uses.is_some(), "odr-uses");
        flag(s.pp_record.is_some(), "pp-record");
        flag(s.requires_target.is_some(), "requires");
        let clang_req = s.requires_clang.is_some() || s.requires_clang_below.is_some();
        flag(clang_req, "requires-clang");
        flag(s.requires_llvm.is_some() || s.requires_llvm_below.is_some(), "requires-llvm");
    }
    let want = [
        "args",
        "ast",
        "ast-filter",
        "ast-implicit",
        "c-test",
        "compile-fail",
        "compile-ok",
        "decl-extents",
        "diag",
        "diag-dup",
        "diag-note",
        "env",
        "exit",
        "fn-names",
        "header-test",
        "inst-report",
        "ir",
        "layout",
        "no-crash",
        "odr-uses",
        "oracle",
        "oven",
        "pp",
        "pp-compare",
        "pp-expected",
        "pp-linemarkers",
        "pp-record",
        "placeholder",
        "requires",
        "requires-clang",
        "requires-llvm",
        "run",
        "run-args",
        "run-stdin",
        "run-stdin-file",
        "skip",
        "std",
        "stdout",
        "stdout-file",
        "strict-diags",
        "vtables",
        "written-refs",
        "xfail",
    ];
    let missing: Vec<_> = want.iter().filter(|w| !seen.contains(**w)).collect();
    assert!(missing.is_empty(), "seed corpus no longer exercises {missing:?}");
}

/// Each fixture's expected status is its file-name prefix.
fn check_fixture_statuses(results: &[TestResult], expected_count: usize) {
    let all = report(results);
    assert_eq!(results.len(), expected_count, "{all}");
    for r in results {
        let file = r.name.rsplit('/').next().unwrap();
        let want = match file.split('-').next().unwrap() {
            "pass" => Status::Pass,
            "fail" => Status::Fail,
            "xfail" => Status::XFail,
            "xpass" => Status::XPass,
            "skip" => Status::Skip,
            "error" => Status::Error,
            "killed" => Status::Killed,
            p => panic!("fixture {file} has no status prefix ({p})"),
        };
        assert_eq!(
            r.status,
            want,
            "{}\n--- full report ---\n{all}",
            report::format_result(r, true)
        );
    }
}

#[test]
fn fixtures_produce_expected_statuses() {
    if !have_clang() {
        return;
    }
    // No fixture here hangs, so the run timeout only bounds a broken run:
    // it is the default, not a short one, so that a crash on a loaded host
    // is still reported as its signal (WP-1888). The hanging fixtures are
    // `fixtures_that_hang_time_out`'s.
    let dir = repo_root().join("xtask/fixtures/basic");
    let o = clang_opts(&[dir]);
    assert!(o.run_timeout >= Duration::from_secs(10), "{:?}", o.run_timeout);
    let results = execute(&o).unwrap();
    // 41 tests: helper.h and Inputs/* are not discovered.
    check_fixture_statuses(&results, 41);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let crash = &by_name("fail-crash.cpp").details;
    assert!(crash.contains("killed by signal"), "{crash}");
    assert!(by_name("fail-no-crash-crash.cpp").details.contains("compiler crashed"));
    assert!(by_name("fail-wrong-stdout.cpp").details.contains("-no\n    +yes"));
    assert!(
        by_name("fail-wrong-exit.cpp").details.contains("expected exit code 0, got exit code 4")
    );
    assert!(by_name("fail-diag-wrong-line.cpp").details.contains("3:11 error"));
    assert!(by_name("fail-strict-unexpected.cpp").details.contains("unexpected diagnostics"));
    assert!(by_name("fail-verify.cpp").details.contains("diagnostics expected but not seen"));
    let has = |n: &str, what: &str| {
        let d = &by_name(n).details;
        assert!(d.contains(what), "{n}: {what:?} not in\n{d}");
    };
    has("fail-pp-golden.cpp", "output differs from fail-pp-golden.cpp.expected (token-wise):");
    has("fail-pp-golden.cpp", "-1:5  3  (pp-number)\n    +1:5  2  (pp-number)\n");
    has("fail-pp-tokens-glued.cpp", "-1:1  ++\n    +1:1  +\n    +1:3  +\n");
    has("fail-pp-text-mode.cpp", "(whitespace-normalized text):");
    has("fail-pp-text-mode.cpp", "-f(a+b);\n    +f( a+b );");
    assert_eq!(
        by_name("skip-kiln-specific.cpp").reason.as_deref(),
        Some("not supported by this compiler (kiln-specific `oven:` directive)")
    );
    assert_eq!(
        by_name("skip-requires-pinned-target.cpp").reason.as_deref(),
        Some("requires target-x86_64; the test targets aarch64 (`aarch64-unknown-linux-gnu`)")
    );
    let reason = by_name("skip-requires-clang.cpp").reason.clone().unwrap_or_default();
    assert!(reason.starts_with("requires clang>=999.0.0; the compiler is clang 19."), "{reason}");
    let reason = by_name("skip-min-oracle.cpp").reason.clone().unwrap_or_default();
    assert!(reason.starts_with("min-oracle 999; the compiler is clang 19."), "{reason}");
    assert!(by_name("pass-module.cpp").log.iter().any(|l| l.contains("--precompile")));
    has(
        "error-module-missing-file.cpp",
        "`module: fx_none=Inputs/no-such-unit.cppm`: no such file",
    );
    assert!(by_name("error-bad-directive.cpp").details.contains("unknown directive `frobnicate`"));
    assert!(by_name("error-missing-stdin-file.cpp").details.contains("cannot read run-stdin-file"));
    let crash = &by_name("error-oracle-binary-crashes.cpp").details;
    assert!(crash.contains("the oracle's binary") && crash.contains("killed by signal"), "{crash}");
}

/// The fixtures whose binary never ends (the test's, the oracle's), under
/// a short run timeout: a hang is a timeout whatever the host's load, so
/// only these may use one (WP-1888).
#[test]
fn fixtures_that_hang_time_out() {
    if !have_clang() {
        return;
    }
    let mut o = clang_opts(&[repo_root().join("xtask/fixtures/hang")]);
    o.run_timeout = Duration::from_secs(1);
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 2);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let hang = &by_name("fail-timeout.cpp").details;
    assert!(hang.contains("test binary timed out"), "{hang}");
    let hang = &by_name("error-oracle-binary-hangs.cpp").details;
    assert!(hang.contains("the oracle's binary") && hang.contains("timed out"), "{hang}");
}

/// `oven:` budgets against a stand-in kiln that compiles with clang and
/// "reports" the canned `<test>.oven.jsonl` beside each fixture.
#[test]
fn oven_budgets_with_a_fake_kiln() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let mut o = clang_opts(&[root.join("xtask/fixtures/oven")]);
    o.compiler = Some(root.join("xtask/fixtures/fake-kiln/kiln"));
    o.no_oracle = true;
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 9);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let has = |n: &str, what: &str| {
        let d = &by_name(n).details;
        assert!(d.contains(what), "{n}: {what:?} not in\n{d}");
    };
    has("fail-over-total-budget.cpp", "oven: total: steps is 116, over the budget of 115");
    has("fail-over-located-budget.cpp", "oven: at 4:15: calls is 1, over the budget of 0");
    has("fail-no-evaluation-at-location.cpp", "no evaluation reported at 3 of the test file");
    has("fail-located-budget-ignores-other-files.cpp", "no evaluation reported at 5");
    has("fail-no-report.cpp", "wrote no readable constexpr report");
    has("fail-malformed-report.cpp", "the total line disagrees with the evaluations");
    has("fail-compile-error-wins.cpp", "expected compile-ok");
    // The report total is logged for a passing test, too.
    assert!(by_name("pass-budgets.cpp").log.iter().any(|l| l.contains("steps=116")), "log");
}

/// Memory limits (`spec/harness.md` "Resource limits") against a stand-in
/// kiln that allocates what `// fake-hog-mib: N` asks for.
#[test]
fn memory_limits_with_a_fake_hog() {
    if !have_clang() {
        return;
    }
    if process::run(Command::new("python3").arg("--version"), Duration::from_secs(30)).is_err() {
        eprintln!("python3 not installed; skipping the memory-limit fixtures");
        return;
    }
    let root = repo_root();
    let dir = root.join("xtask/fixtures/memory");
    let mut o = clang_opts(std::slice::from_ref(&dir));
    o.compiler = Some(root.join("xtask/fixtures/fake-hog/kiln"));
    o.no_oracle = true;
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 8);
    let by_name = |rs: &[TestResult], n: &str| rs.iter().find(|r| r.name.ends_with(n)).cloned();
    let has = |rs: &[TestResult], n: &str, what: &str| {
        let r = by_name(rs, n).unwrap_or_else(|| panic!("{n} did not run"));
        let text = report::format_result(&r, false);
        assert!(text.contains(what), "{n}: {what:?} not in\n{text}");
    };
    has(
        &results,
        "killed-compiler-hog.cpp",
        "KILLED xtask/fixtures/memory/killed-compiler-hog.cpp (memory limit 8192 MiB)\n",
    );
    has(
        &results,
        "killed-compiler-hog.cpp",
        "the compiler ran out of memory under the 8192 MiB address-space cap + 1024 MiB kiln \
         stack allowance",
    );
    has(&results, "killed-compiler-hog.cpp", "MemoryError");
    has(&results, "killed-compiler-hog.cpp", "[mem<=9216 MiB]");
    has(&results, "killed-xfail-does-not-mask.cpp", "(memory limit 8192 MiB)");
    has(&results, "killed-compiler-over-budget.cpp", "(memory limit 256 MiB)");
    let cap = if cfg!(target_os = "linux") { 342 } else { 1280 };
    has(&results, "killed-compiler-over-budget.cpp", &format!("[mem<={cap} MiB]"));
    has(&results, "killed-compiler-over-budget.cpp", "MemoryError");
    has(&results, "killed-run-binary-over-budget.cpp", "the test binary ran out of memory");
    has(&results, "killed-run-binary-over-budget.cpp", "std::bad_alloc");
    has(&results, "killed-run-binary-over-budget.cpp", "[mem<=256 MiB]");
    let counts = report::Counts::of(&results);
    let summary = report::format_summary(&counts, results.len(), Duration::ZERO);
    assert!(summary.starts_with("test result: FAILED.") && summary.contains("; 4 killed;"));
    assert!(!CorpusOutcome::Ran { counts, total: 8, elapsed: Duration::ZERO }.passes());

    // `--mem-limit 0` lifts the default cap but not a test's `mem<=N`.
    o.mem_limit_mib = 0;
    o.filter = Some("budget".into());
    let results = execute(&o).unwrap();
    let status = |rs: &[TestResult], n: &str| by_name(rs, n).map(|r| r.status);
    assert_eq!(results.len(), 4, "{}", report(&results));
    assert_eq!(status(&results, "error-bad-budget.cpp"), Some(Status::Error));
    assert_eq!(status(&results, "killed-compiler-over-budget.cpp"), Some(Status::Killed));
    assert_eq!(status(&results, "killed-run-binary-over-budget.cpp"), Some(Status::Killed));
    assert_eq!(status(&results, "pass-budget-plus-stack-allowance.cpp"), Some(Status::Pass));

    // A lower `--mem-limit` reaches the test binary, which gets no stack
    // allowance.
    o.mem_limit_mib = 256;
    o.filter = Some("pass-run-binary-fits".into());
    let results = execute(&o).unwrap();
    assert_eq!(status(&results, "pass-run-binary-fits.cpp"), Some(Status::Killed));
    has(&results, "pass-run-binary-fits.cpp", "(memory limit 256 MiB)");

    if cfg!(target_os = "linux") {
        o.mem_limit_mib = 0;
        o.filter = None;
        o.paths = vec![root.join("xtask/fixtures/memory-adaptive/over-cap.cpp")];
        let results = execute(&o).unwrap();
        assert_eq!(status(&results, "over-cap.cpp"), Some(Status::Killed));
        has(&results, "over-cap.cpp", "256 MiB address-space cap + 86 MiB kiln stack allowance");
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn capped_kiln_oracle_and_external_default_to_one_arena() {
    use std::os::unix::fs::PermissionsExt;

    // An inherited setting is intentionally preserved by the harness.
    if std::env::var_os("MALLOC_ARENA_MAX").is_some() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("xtask-capped-arena-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let kiln = dir.join("kiln++");
    let clang = dir.join("clang++");
    let source = dir.join("t.cpp");
    std::fs::write(&source, "//@ verify\nint x;\n").unwrap();
    for (path, version, check) in [
        (&kiln, "kiln version test", r#"[ "${MALLOC_ARENA_MAX-}" = 1 ]"#),
        (&clang, "clang version 22.0.0", r#"[ -z "${MALLOC_ARENA_MAX+x}" ]"#),
    ] {
        std::fs::write(
            path,
            format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '{version}'; exit 0; fi\n{check}\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let opts = Options {
        compiler: Some(clang),
        oracle: Some(kiln.clone()),
        no_gcc: true,
        mem_limit_mib: 256,
        jobs: Some(1),
        paths: vec![source],
        ..Options::default()
    };
    let results = execute(&opts).unwrap();
    let cap = process::MemLimit::from_mib(256);
    let probe = process::RssProbe::detect(&dir);
    let measure = external::Measure { probe: &probe, scratch: &dir };
    let summary = [None, Some(&measure)]
        .map(|mode| external::run(&dir, &kiln, CompilerKind::Kiln, 1, cap, mode).unwrap().1);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, Status::Pass, "{}", report(&results));
    assert!(summary.iter().all(|s| s.counts == [1, 0, 0, 0, 0]), "{summary:?}");
}

/// Every kiln++ of a run has the held-variable check on
/// (`spec/harness.md` "The held-variable check"), the PCH producer of
/// `--pch-diff` and an `--external` case included.
#[cfg(unix)]
#[test]
fn every_kiln_compile_checks_held_variables() {
    use std::os::unix::fs::PermissionsExt;

    // Set by the caller: every compile inherits the caller's value.
    if std::env::var_os("KILN_VERIFY_HELD_VARS").is_some()
        || std::env::var_os("KILN_VERIFY_USE_MARKS").is_some()
    {
        return;
    }
    let dir = std::env::temp_dir().join(format!("xtask-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (kiln, log) = (dir.join("kiln++"), dir.join("log"));
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'kiln version test'; exit 0; fi\n\
         echo \"${{KILN_VERIFY_HELD_VARS-unset}} ${{KILN_VERIFY_USE_MARKS-unset}} $*\" >> '{}'\n",
        log.display()
    );
    std::fs::write(&kiln, script).unwrap();
    std::fs::set_permissions(&kiln, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.join("t.h"), "int x;\n").unwrap();
    std::fs::write(dir.join("t.cpp"), "//@ verify\n#include \"t.h\"\nint y;\n").unwrap();
    let runs = |pch_diff| {
        let opts = Options {
            compiler: Some(kiln.clone()),
            no_oracle: true,
            no_gcc: true,
            jobs: Some(1),
            pch_diff,
            paths: vec![dir.join("t.cpp")],
            ..Options::default()
        };
        execute(&opts).unwrap();
        let text = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_file(&log).unwrap();
        text.lines().filter(|l| l.contains("-std=")).map(str::to_owned).collect::<Vec<_>>()
    };
    let plain = runs(None);
    let pch = runs(Some(crate::util::pch_diff::PchDiff::Snapshot));
    external::run(&dir, &kiln, CompilerKind::Kiln, 1, process::MemLimit::from_mib(1024), None)
        .unwrap();
    let outside = std::fs::read_to_string(&log).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!plain.is_empty());
    assert!(pch.iter().any(|l| l.contains("c++-header")), "{pch:?}");
    let all = plain.iter().map(String::as_str).chain(pch.iter().map(String::as_str));
    for l in all.chain(outside.lines()) {
        assert!(l.starts_with("1 1 "), "{l}");
    }
}

/// A `KILN_VERIFY_HELD_VARS` of the caller's environment (`0` switches the
/// check off) is left to be inherited.
#[test]
fn a_set_held_variable_check_is_inherited() {
    let var = |set| {
        let mut c = Command::new("kiln++");
        runner::verify_held_vars_unless(&mut c, set);
        c.get_envs()
            .find(|(k, _)| *k == "KILN_VERIFY_HELD_VARS")
            .map(|(_, v)| v.map(ToOwned::to_owned))
    };
    assert_eq!(var(false), Some(Some("1".into())));
    assert_eq!(var(true), None);
}

/// [`runner::verify_held_vars`] asks the harness's own environment, seen in a
/// child process of this test with the variable at `0`, and without it.
#[test]
fn a_switched_off_held_variable_check_stays_off() {
    const CHILD: &str = "XTASK_TEST_HELD_VARS_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let mut c = Command::new("kiln++");
        runner::verify_held_vars(&mut c);
        let set = c.get_envs().find(|(k, _)| *k == "KILN_VERIFY_HELD_VARS");
        println!("child sets {:?}", set.map(|(_, v)| v));
        return;
    }
    let name = concat!(module_path!(), "::a_switched_off_held_variable_check_stays_off");
    let (_, name) = name.split_once("::").unwrap();
    let child = |outer: Option<&str>| {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args([name, "--exact", "--nocapture"]).env(CHILD, "1");
        match outer {
            Some(v) => c.env("KILN_VERIFY_HELD_VARS", v),
            None => c.env_remove("KILN_VERIFY_HELD_VARS"),
        };
        let out = c.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        let (_, set) = text.split_once("child sets ").expect("the child ran the test");
        set.lines().next().unwrap().to_owned()
    };
    assert_eq!(child(Some("0")), "None");
    assert_eq!(child(None), r#"Some(Some("1"))"#);
}

/// The GCC oracle (`spec/harness.md` "GCC oracle") against the fake kiln
/// and the fake GCC of `xtask/fixtures/fake-gcc`: verdicts, run output,
/// and the advisory outcome of a GCC crash, ICE or `sorry`.
#[test]
fn gcc_oracle_with_a_fake_gcc() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let dir = root.join("xtask/fixtures/gcc");
    let fake_gcc = root.join("xtask/fixtures/fake-gcc/g++");
    let mut o = clang_opts(std::slice::from_ref(&dir));
    o.compiler = Some(root.join("xtask/fixtures/fake-kiln/kiln"));
    o.gcc = Some(fake_gcc.clone());
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 13);
    let by_name = |rs: &[TestResult], n: &str| rs.iter().find(|r| r.name.ends_with(n)).cloned();
    let text = |rs: &[TestResult], n: &str| report::format_result(&by_name(rs, n).unwrap(), false);
    let has = |n: &str, what: &str| {
        let t = text(&results, n);
        assert!(t.contains(what), "{n}: {what:?} not in\n{t}");
    };
    has("pass-advisory-ice.cpp", "[advisory: oracle crashed (internal compiler error)]");
    has("pass-advisory-sorry.cpp", "[advisory: oracle crashed (sorry, unimplemented)]");
    has("pass-advisory-signal.cpp", "[advisory: oracle crashed (");
    has("error-gcc-rejects-compile-ok.cpp", "rejects this compile-ok test");
    has("error-gcc-accepts-compile-fail.cpp", "accepts this compile-fail test");
    has("error-xfail-does-not-mask-gcc.cpp", "rejects this compile-ok test");
    has("fail-run-stdout-differs.cpp", "stdout differs from the GCC oracle");
    has("fail-run-exit-differs.cpp", "exit differs from the GCC oracle");
    let counts = report::Counts::of(&results);
    assert_eq!(counts.advisory(), 3);
    // Every fixture GCC gave a verdict on (all but the advisory three and
    // the skipped one) counts as a comparison (spec/harness.md "Output").
    let compared: Vec<&str> =
        results.iter().filter(|r| r.gcc_compared).map(|r| r.name.as_str()).collect();
    assert_eq!(compared.len(), 9, "{compared:?}");
    assert!(results.iter().all(|r| !(r.gcc_compared && r.advisory.is_some())));
    let summary = report::format_summary(&counts, results.len(), Duration::ZERO);
    assert!(summary.contains("; 9 compared with gcc; 3 advisory; 13 tests"), "{summary}");
    // Without a GCC the comparisons are dropped, never failed: only kiln's
    // own checks remain (the `error-` fixtures pass, the run diffs pass).
    o.no_gcc = true;
    let results = execute(&o).unwrap();
    assert!(
        results.iter().all(|r| !r.status.is_failure() && r.advisory.is_none() && !r.gcc_compared),
        "{}",
        report(&results)
    );
    // `skip(gcc)` applies when GCC is the compiler under test.
    let mut g = clang_opts(std::slice::from_ref(&dir));
    g.compiler = Some(fake_gcc);
    g.filter = Some("skip-gcc".into());
    let results = execute(&g).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, Status::Skip, "{}", report(&results));
    // An explicitly named GCC that does not run is an infrastructure error.
    o.no_gcc = false;
    o.gcc = Some(root.join("xtask/fixtures/no-such-gcc"));
    assert!(execute(&o).unwrap_err().contains("the GCC oracle"));
}

/// GCC as the compiler under test (WP-1249, spec/harness.md "GCC as the
/// compiler under test") with the fake GCC, which rejects the kiln/clang
/// flags GCC 16.1 rejects: the flags reach it in GCC's spelling, the
/// verdict and run output are checked, `diag:`/`strict-diags` are not,
/// and `xfail(gcc)`/`skip(gcc)` apply.
#[test]
fn gcc_as_the_compiler_under_test() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let mut o = clang_opts(&[root.join("xtask/fixtures/gcc-compiler")]);
    o.compiler = Some(root.join("xtask/fixtures/fake-gcc/g++"));
    o.no_gcc = true;
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 12);
    let flags = results.iter().find(|r| r.name.ends_with("pass-flags-in-gcc-spelling.cpp"));
    let log = flags.unwrap().log.join("\n");
    assert!(log.contains("-fmax-errors=5 -fconstexpr-ops-limit=1000"), "{log}");
    assert!(!log.contains("--gcc-toolchain") && !log.contains("-resource-dir"), "{log}");
    assert!(
        log.contains("tests/support/meta-header"),
        "the stand-in kiln_meta.h comes first: {log}"
    );
    assert!(!log.contains("-lstdc++exp"), "a compile that does not link: {log}");
    let run = results.iter().find(|r| r.name.ends_with("pass-run-output.cpp"));
    let log = run.unwrap().log.join("\n");
    assert!(log.contains("-lstdc++exp"), "a link names libstdc++exp: {log}");
    // WP-1261: every GCC command of a `unit:` test (the test file, the
    // unit, the link) gets GCC's spelling; the clang oracle gets the
    // test's flags unchanged.
    let unit = results.iter().find(|r| r.name.ends_with("pass-unit-two-step-run.cpp")).unwrap();
    let gcc: Vec<&String> = unit.log.iter().filter(|l| l.contains("fake-gcc/g++")).collect();
    assert_eq!(gcc.len(), 4, "flag probe, test file, unit, link: {gcc:#?}");
    assert!(gcc[0].contains("gcc-flag-probe.cpp"), "{}", gcc[0]);
    for l in &gcc {
        for clang_only in [
            "-Qunused-arguments",
            "-Rpass-missed",
            "-Wunreachable-code-aggressive",
            "-fno-crash-diagnostics",
        ] {
            assert!(!l.contains(clang_only), "{clang_only} reached GCC: {l}");
        }
        assert!(l.contains("-Werror=unused-variable"), "{l}");
    }
    assert!(gcc[2].contains("unit-five.cpp") && gcc[2].contains("tests/support/meta-header"));
    let link = gcc[3].split(" [mem").next().unwrap();
    assert!(link.ends_with("-lstdc++exp"), "libstdc++exp last: {link}");
    let oracle = unit.log.iter().filter(|l| l.starts_with("$ clang++-19")).collect::<Vec<_>>();
    assert!(oracle.iter().any(|l| l.contains("-Qunused-arguments")), "{oracle:#?}");
    let warn = results.iter().find(|r| r.name.ends_with("pass-clang-warning-flags.cpp"));
    let log = warn.unwrap().log.join("\n");
    assert!(log.contains("-Wall -Werror=unused-variable"), "{log}");
    for clang_only in ["-Weverything", "-Wno-c++98-compat", "invalid-static-assert", "-Rsearch"] {
        assert!(!log.contains(clang_only), "{clang_only} reached GCC: {log}");
    }
    let probe = results.iter().find(|r| r.name.ends_with("skip-flags-gcc-rejects.cpp")).unwrap();
    let why = probe.reason.as_deref().unwrap_or_default();
    assert!(
        why.starts_with("GCC under test: GCC rejects the test's flags")
            && why.contains("-fsanitize-ignorelist="),
        "{why}"
    );
}

/// A clang oracle compile that dies of a signal is retried once
/// (spec/harness.md "Oracle", WP-1254): a retry that succeeds leaves an
/// advisory on a PASS, a second crash stays ERROR, and rejections, SIGKILL
/// and memory exhaustion are never retried. The compiler under test never
/// is.
#[test]
fn clang_oracle_crash_is_retried_once() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let dir = root.join("xtask/fixtures/oracle-crash");
    let fake_clang = root.join("xtask/fixtures/fake-clang/clang++");
    let mut o = clang_opts(std::slice::from_ref(&dir));
    o.oracle = Some(fake_clang.clone());
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 6);
    let by_name = |rs: &[TestResult], n: &str| rs.iter().find(|r| r.name.ends_with(n)).cloned();
    let has = |n: &str, what: &str| {
        let t = report::format_result(&by_name(&results, n).unwrap(), false);
        assert!(t.contains(what), "{n}: {what:?} not in\n{t}");
    };
    for n in ["pass-segv-once-run.cpp", "pass-driver-segv-once-run.cpp"] {
        has(n, "[advisory: oracle crashed once (signal 11), retry ok]");
    }
    has("error-segv-twice-run.cpp", "rejected the test (killed by signal 11)");
    has("error-reject-not-retried-run.cpp", "fake rejection");
    has("error-sigkill-not-retried-run.cpp", "rejected the test (killed by signal 9)");
    has("error-oom-not-retried-run.cpp", "LLVM ERROR: out of memory");
    // WP-1264: the clang oracle's compiles leave no crash reproducer.
    let retried = by_name(&results, "pass-segv-once-run.cpp").unwrap();
    let oracle: Vec<&String> =
        retried.log.iter().filter(|l| l.contains("fake-clang/clang++ ")).collect();
    assert!(!oracle.is_empty(), "{:#?}", retried.log);
    for l in oracle {
        assert!(l.contains("-fno-crash-diagnostics"), "{l}");
    }
    let advised: Vec<&str> =
        results.iter().filter(|r| r.advisory.is_some()).map(|r| r.name.as_str()).collect();
    assert_eq!(advised.len(), 2, "{advised:?}");
    let counts = report::Counts::of(&results);
    let summary = report::format_summary(&counts, results.len(), Duration::ZERO);
    assert!(summary.contains("; 2 advisory; 6 tests"), "{summary}");
    // The crash is the compiler's: FAIL, not retried, no advisory.
    let mut c = clang_opts(std::slice::from_ref(&dir));
    c.compiler = Some(fake_clang);
    c.filter = Some("pass-segv-once".into());
    let results = execute(&c).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, Status::Fail, "{}", report(&results));
    assert!(results[0].advisory.is_none(), "{}", report(&results));
}

/// `KILN_REQUIRE_DEBUGGERS` is required only by exactly `1`, and the
/// debugger corpus is a default root (WP-816, spec/harness.md "Debugger
/// tests"; the SKIP/ERROR decision is `runner::compat_tests`).
#[test]
fn debugger_corpus_is_a_default_root() {
    assert!(require_debuggers_from(Some("1")) && require_debuggers_from(Some(" 1\n")));
    assert!(!require_debuggers_from(None) && !require_debuggers_from(Some("0")));
    assert!(!require_debuggers_from(Some("")) && !require_debuggers_from(Some("true")));
    let root = repo_root();
    let roots = discover::default_roots(&root);
    assert!(roots.contains(&root.join("tests/debuginfo")), "{roots:?}");
    assert!(roots.contains(&root.join("tests/conformance")), "{roots:?}");
}

/// `cargo xtask test tests/mangle` also runs the mangling differential
/// (WP-1034, spec/harness.md "The mangling differential"): a path in
/// tests/mangle or a directory holding it selects it; the default roots and
/// other directories do not.
#[test]
fn mangle_corpus_paths() {
    let root = repo_root();
    let p = |v: &[&str]| v.iter().map(PathBuf::from).collect::<Vec<_>>();
    assert!(names_mangle_corpus(&root, &p(&["tests/mangle"])));
    assert!(names_mangle_corpus(&root, &p(&["tests/mangle/basic.cpp"])));
    assert!(names_mangle_corpus(&root, &p(&["tests/conformance", "tests"])));
    assert!(names_mangle_corpus(&root, &[root.join("tests/mangle/")]));
    assert!(!names_mangle_corpus(&root, &[]));
    assert!(!names_mangle_corpus(&root, &p(&["tests/conformance"])));
    assert!(!names_mangle_corpus(&root, &p(&["tests/mangle/no-such-file.cpp"])));
}

/// `KILN_REQUIRE_GCC=1` ([`Options::require_gcc`]): a run without a usable
/// GCC oracle is an infrastructure error (exit 2), never a run with the
/// `oracle: gcc` comparisons dropped (spec/harness.md "GCC oracle").
#[test]
fn require_gcc_makes_a_missing_gcc_an_error() {
    let root = repo_root();
    let fake_gcc = root.join("xtask/fixtures/fake-gcc/g++");
    let mut o = Options { gcc: Some(fake_gcc.clone()), require_gcc: true, ..Options::default() };
    let (path, version) = gcc_oracle(&o).unwrap().expect("the fake GCC is a GCC");
    assert_eq!(path, fake_gcc);
    assert_eq!(version, "g++ (GCC) 16.1.0-fake (xtask fixture)");
    // Dropping it explicitly is still an error under the requirement.
    o.no_gcc = true;
    let e = gcc_oracle(&o).unwrap_err();
    assert!(e.starts_with("KILN_REQUIRE_GCC=1 and no usable GCC oracle") && e.contains("--no-gcc"));
    o.no_gcc = false;
    o.no_oracle = true;
    assert!(gcc_oracle(&o).unwrap_err().contains("--no-oracle"));
    // `execute` fails before running a test (no clang needed: --no-oracle).
    o.compiler = Some(root.join("xtask/fixtures/fake-kiln/kiln"));
    o.paths = vec![root.join("xtask/fixtures/gcc")];
    assert!(execute(&o).unwrap_err().starts_with("KILN_REQUIRE_GCC=1"));
    // The default GCC (`g++-16`, KILN_GCC unset) missing: dropped without
    // the requirement, an error with it. (Skipped where g++-16 is on PATH.)
    let o = Options { require_gcc: true, ..Options::default() };
    if crate::util::identify(Path::new(crate::oracle::GCC_DEFAULT)).is_err() {
        let e = gcc_oracle_with(&o, None).unwrap_err();
        assert!(e.contains("set KILN_GCC or --gcc to GCC 16.1"), "{e}");
        let o = Options { require_gcc: false, ..o };
        assert_eq!(gcc_oracle_with(&o, None), Ok(None));
    }
    // A named GCC that does not run stays the error it was.
    let o = Options { require_gcc: false, ..Options::default() };
    let missing = root.join("xtask/fixtures/no-such-gcc").display().to_string();
    assert!(gcc_oracle_with(&o, Some(&missing)).unwrap_err().contains("the GCC oracle"));
}

#[test]
fn oracle_mismatches_are_detected() {
    if !have_clang() {
        return;
    }
    if detect_kind(Path::new("clang++-22")).is_err() {
        eprintln!("clang++-22 not installed; skipping the oracle-mismatch test");
        return;
    }
    let mut o = clang_opts(&[repo_root().join("xtask/fixtures/oracle")]);
    o.oracle = Some("clang++-22".into());
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 6);
}

#[test]
fn filter_and_no_tests() {
    if !have_clang() {
        return;
    }
    let mut o = clang_opts(&[repo_root().join("xtask/fixtures/basic")]);
    o.filter = Some("pass-qualified".into());
    let results = execute(&o).unwrap();
    assert_eq!(results.len(), 1);
    o.filter = Some("no-such-test".into());
    assert_eq!(execute(&o).unwrap_err(), "no tests selected");
    let mut o = clang_opts(&[]);
    o.compiler = Some("/nonexistent/compiler".into());
    assert!(execute(&o).unwrap_err().contains("cannot run compiler"));
}

/// `expect: debugger` (WP-814): gdb and lldb scripts against clang 19's
/// `-O0 -g` binaries, one fixture per outcome.
#[test]
fn debugger_fixtures_with_clang() {
    let on_path = |n: &str| {
        std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(n).is_file()))
    };
    if !have_clang() || !on_path("gdb") || !on_path("lldb-19") {
        return;
    }
    let results = execute(&clang_opts(&[repo_root().join("xtask/fixtures/debugger")])).unwrap();
    check_fixture_statuses(&results, 4);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let d = &by_name("fail-gdb-wrong-value.cpp").details;
    assert!(d.contains("gdb: no line contains `$1 = 43`"), "{d}");
    let d = &by_name("fail-gdb-out-of-order.cpp").details;
    assert!(d.contains("gdb: no line contains `$1 = 1`"), "{d}");
    let d = &by_name("error-debugger-no-check.cpp").details;
    assert!(d.contains("`gdb:` commands without a `gdb-check`"), "{d}");
}

/// `expect: ast` with clang as the compiler under test: its JSON dump is
/// normalized in-process and compared with the golden.
#[test]
fn ast_fixtures_with_clang() {
    if !have_clang() {
        return;
    }
    let results = execute(&clang_opts(&[repo_root().join("xtask/fixtures/ast/clang")])).unwrap();
    check_fixture_statuses(&results, 8);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let has = |n: &str, what: &str| {
        let d = &by_name(n).details;
        assert!(d.contains(what), "{n}: {what:?} not in\n{d}");
    };
    has("fail-golden-differs.cpp", "-  `-IntegerLiteral 'int' 2\n");
    has("fail-golden-differs.cpp", "+  `-IntegerLiteral 'int' 1\n");
    has("fail-compile-error.cpp", "expected the AST dump, but the compiler failed");
    has("fail-unexpected-diag.cpp", "unexpected diagnostics");
    has("error-missing-golden.cpp", "`cargo xtask clang-ast <test>`");
    has("error-unsupported-construct.cpp", "unsupported SourceLocExpr");
    let logged = |n: &str, what: &str| by_name(n).log.iter().any(|l| l.contains(what));
    assert!(
        logged("pass-dump.cpp", "-Xclang -ast-dump "),
        "constexpr values come from the text dump"
    );
    assert!(!logged("pass-filter.cpp", "-Xclang -ast-dump "), "no constexpr value, no text dump");
}

/// `--shard K/N` (spec/harness.md "Command line"; the CI fan-out of
/// "CI"): shards 1/3, 2/3 and 3/3 of a fixture directory partition its
/// sorted test list round-robin, each test with the outcome it has in the
/// unsharded run, and a shard past the end of a short list is empty
/// rather than an error.
#[test]
fn shards_partition_the_test_list() {
    assert_eq!(Shard::parse("2/3"), Ok(Shard { index: 2, count: 3 }));
    assert_eq!(Shard::parse("1/1"), Ok(Shard { index: 1, count: 1 }));
    for bad in ["0/3", "4/3", "3", "a/b", "1/0", "", "1/3/5", "-1/3"] {
        assert!(Shard::parse(bad).is_err(), "{bad:?} should be rejected");
    }
    assert_eq!(Shard { index: 2, count: 6 }.to_string(), "2/6");
    let o = parse_args(strings(&["--shard=2/4"])).unwrap().unwrap();
    assert_eq!(o.shard, Some(Shard { index: 2, count: 4 }));
    assert!(parse_args(strings(&["--shard", "5/4"])).is_err());
    assert!(parse_args(strings(&["--shard"])).is_err());
    if !have_clang() {
        return;
    }
    let dir = repo_root().join("xtask/fixtures/ast/clang");
    let outcomes = |shard| {
        let o = Options { shard, ..clang_opts(std::slice::from_ref(&dir)) };
        let results = execute(&o).unwrap();
        results.into_iter().map(|r| (r.name, r.status)).collect::<Vec<_>>()
    };
    let all = outcomes(None);
    assert_eq!(all.len(), 8);
    let mut union = Vec::new();
    for k in 1..=3 {
        let got = outcomes(Some(Shard { index: k, count: 3 }));
        let want: Vec<_> = all.iter().skip(k - 1).step_by(3).cloned().collect();
        assert_eq!(got, want, "shard {k}/3");
        union.extend(got);
    }
    union.sort();
    let mut sorted = all.clone();
    sorted.sort();
    assert_eq!(union, sorted, "the shards are exactly the unsharded run");
    assert!(outcomes(Some(Shard { index: 9, count: 9 })).is_empty());
}

/// `expect: ast` with kiln (a fake that prints canned dumps) as the compiler
/// under test, and clang's normalized dump as the `oracle: clang` check.
#[test]
fn ast_fixtures_with_a_fake_kiln() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let mut o = clang_opts(&[root.join("xtask/fixtures/ast/kiln")]);
    o.compiler = Some(root.join("xtask/fixtures/fake-kiln/kiln"));
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 7);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let has = |n: &str, what: &str| {
        let d = &by_name(n).details;
        assert!(d.contains(what), "{n}: {what:?} not in\n{d}");
    };
    let logged = |n: &str, what: &str| by_name(n).log.iter().any(|l| l.contains(what));
    assert!(logged("pass-dump.cpp", "-fsyntax-only -fdump-ast "));
    assert!(logged("pass-filter-passed.cpp", "-fdump-ast -fdump-ast-filter=x "));
    has("fail-dump-differs.cpp", "dump differs from fail-dump-differs.cpp.expected");
    has("fail-oracle-disagrees.cpp", "the oracle's normalized dump differs");
    has("error-oracle-cannot-normalize.cpp", "cannot normalize the AST dump of clang++-19");
    // Without `oracle: clang` clang is never run.
    assert!(!logged("pass-dump.cpp", "clang++-19"));
    assert!(logged("pass-oracle-agrees.cpp", "clang++-19"));

    // `--no-oracle` drops the oracle half, and with it the oracle failures.
    o.no_oracle = true;
    let results = execute(&o).unwrap();
    for n in ["fail-oracle-disagrees.cpp", "error-oracle-cannot-normalize.cpp"] {
        let r = results.iter().find(|r| r.name.ends_with(n)).unwrap();
        assert_eq!(r.status, Status::Pass, "{}", report::format_result(r, true));
    }
}

/// `skip(clang)` implies `oracle: none` (spec/harness.md, directives): with
/// kiln under test the oracle (a clang) is not run for such a test, and
/// under clang the test is a SKIP.
#[test]
fn skip_clang_drops_the_oracle() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let mut o = clang_opts(&[root.join("xtask/fixtures/skip-clang")]);
    o.compiler = Some(root.join("xtask/fixtures/fake-kiln/kiln"));
    let results = execute(&o).unwrap();
    let all = report(&results);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let logged = |n: &str, what: &str| by_name(n).log.iter().any(|l| l.contains(what));
    for n in ["run-skip-clang.cpp", "run-oracle.cpp"] {
        assert_eq!(by_name(n).status, Status::Pass, "{all}");
    }
    assert!(!logged("run-skip-clang.cpp", "clang++-19"), "{all}");
    assert!(logged("run-oracle.cpp", "clang++-19"), "{all}");
    let results = execute(&clang_opts(&[root.join("xtask/fixtures/skip-clang")])).unwrap();
    let r = results.iter().find(|r| r.name.ends_with("run-skip-clang.cpp")).unwrap();
    assert_eq!(r.status, Status::Skip);
}

/// `expect: layout` / `expect: vtables` with kiln (a fake that prints canned
/// dumps) as the compiler under test, compared with clang's dumps; without
/// an oracle there is no reference, so every test is a SKIP.
#[test]
fn dump_fixtures_with_a_fake_kiln() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let mut o = clang_opts(&[root.join("xtask/fixtures/dumps/kiln")]);
    o.compiler = Some(root.join("xtask/fixtures/fake-kiln/kiln"));
    let results = execute(&o).unwrap();
    check_fixture_statuses(&results, 8);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let has = |n: &str, what: &str| {
        let d = &by_name(n).details;
        assert!(d.contains(what), "{n}: {what:?} not in\n{d}");
    };
    let logged = |n: &str, what: &str| by_name(n).log.iter().any(|l| l.contains(what));
    assert!(logged("pass-layout.cpp", "-fsyntax-only -fdump-record-layouts "));
    assert!(logged("pass-layout.cpp", "-fsyntax-only -Xclang -fdump-record-layouts-complete "));
    assert!(logged("pass-vtables.cpp", "-fsyntax-only -fdump-vtable-layouts "));
    assert!(logged("pass-vtables.cpp", "-S -emit-llvm -Xclang -fdump-vtable-layouts "));
    // The first differing block, both texts, and a diff.
    has(
        "fail-layout-differs.cpp",
        "record layout block 2 differs from the oracle's (2 blocks, oracle 2):\n\
         --- oracle ---\n             0 | struct A\n",
    );
    has("fail-layout-differs.cpp", "--- actual ---\n             0 | struct A\n");
    has("fail-layout-differs.cpp", "-         4 |   int i\n    +         2 |   int i\n");
    has("xfail-layout-differs.cpp", "record layout block 2 differs");
    has("fail-layout-no-dump.cpp", "the compiler dumped no record layout");
    has("fail-layout-diag-missing.cpp", "no such warning");
    has("fail-vtables-differs.cpp", "as sets of blocks (13 blocks, oracle 14)");
    has(
        "fail-vtables-differs.cpp",
        "block `Vtable for 'D' (13 entries).` differs (-oracle +actual):\n",
    );
    has("fail-vtables-differs.cpp", "-   9 | vcall_offset (-32)\n    +   9 | vcall_offset (-16)");
    has(
        "fail-vtables-differs.cpp",
        "only in the oracle's dump (1):\n    VTable indices for 'V' (1 entries).\n",
    );
    has("error-vtables-oracle-emits-none.cpp", "dumped no vtable; clang dumps a vtable only");

    o.no_oracle = true;
    let results = execute(&o).unwrap();
    assert_eq!(results.len(), 8);
    for r in &results {
        assert_eq!(r.status, Status::Skip, "{}", report::format_result(r, true));
        let reason = r.reason.as_deref().unwrap_or_default();
        assert!(reason.starts_with("no oracle (`expect: "), "{reason}");
    }
}

/// `expect: layout` / `expect: vtables` with clang as both the compiler and
/// the oracle (the corpus self-check): no comparison, but the dump must be
/// produced, non-empty, and the diagnostics must match.
#[test]
fn dump_fixtures_with_clang() {
    if !have_clang() {
        return;
    }
    let results = execute(&clang_opts(&[repo_root().join("xtask/fixtures/dumps/clang")])).unwrap();
    check_fixture_statuses(&results, 5);
    let by_name = |n: &str| results.iter().find(|r| r.name.ends_with(n)).unwrap();
    let has = |n: &str, what: &str| {
        let d = &by_name(n).details;
        assert!(d.contains(what), "{n}: {what:?} not in\n{d}");
    };
    has("fail-vtables-not-emitted.cpp", "the compiler dumped no vtable");
    has(
        "fail-layout-compile-error.cpp",
        "expected the record layout dump, but the compiler failed",
    );
    // One compile each: the oracle is the compiler under test.
    for n in ["pass-layout.cpp", "pass-vtables.cpp"] {
        assert_eq!(by_name(n).log.iter().filter(|l| l.starts_with("$ ")).count(), 1, "{n}");
    }
}

/// `--update` rewrites an existing `.expected`; it never creates one.
#[test]
fn update_rewrites_existing_goldens() {
    if !have_clang() {
        return;
    }
    let root = repo_root();
    let dir =
        target_dir(&root).unwrap().join(format!("xtask-selftest-update-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let test = dir.join("golden.cpp");
    let golden = dir.join("golden.cpp.expected");
    let fresh = dir.join("fresh.cpp");
    std::fs::write(&test, "//@ expect: pp\n#define V 3\nV\n").unwrap();
    std::fs::write(&golden, "stale\n").unwrap();
    std::fs::write(&fresh, "//@ expect: pp\nx\n").unwrap();
    let ast = dir.join("ast.cpp");
    let ast_golden = dir.join("ast.cpp.expected");
    std::fs::write(&ast, "//@ expect: ast\nint v = 3;\n").unwrap();
    std::fs::write(&ast_golden, "stale\n").unwrap();
    let fresh_ast = dir.join("fresh-ast.cpp");
    std::fs::write(&fresh_ast, "//@ expect: ast\nint w;\n").unwrap();

    let mut o = clang_opts(std::slice::from_ref(&dir));
    o.no_oracle = true;
    let status = |r: &[TestResult], n: &str| r.iter().find(|r| r.name.ends_with(n)).unwrap().status;
    // An `ast` test without a golden is broken, `--update` or not.
    let others_pass = |r: &[TestResult]| {
        assert_eq!(status(r, "/fresh-ast.cpp"), Status::Error, "{}", report(r));
        r.iter().filter(|r| !r.name.ends_with("/fresh-ast.cpp")).all(|r| r.status == Status::Pass)
    };
    let r = execute(&o).unwrap();
    assert_eq!(status(&r, "/golden.cpp"), Status::Fail);
    assert_eq!(status(&r, "/ast.cpp"), Status::Fail);

    o.update = true;
    let r = execute(&o).unwrap();
    assert!(others_pass(&r), "{}", report(&r));
    assert_eq!(r.iter().filter(|r| r.updated).count(), 2);
    assert_eq!(std::fs::read_to_string(&golden).unwrap(), "3\n");
    assert_eq!(
        std::fs::read_to_string(&ast_golden).unwrap(),
        "TranslationUnitDecl\n`-VarDecl v 'int' cinit\n  `-IntegerLiteral 'int' 3\n"
    );
    assert!(!dir.join("fresh.cpp.expected").exists());
    assert!(!dir.join("fresh-ast.cpp.expected").exists());

    o.update = false;
    let r = execute(&o).unwrap();
    assert!(others_pass(&r), "{}", report(&r));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `spec/harness.md` "CI": `cargo xtask ci` passes only if neither corpus
/// run has a FAIL, XPASS or ERROR (XFAIL and SKIP are allowed), an
/// infrastructure error fails it, and a skipped run (the clang self-check
/// under `--quick` or without clang) does not.
/// `xtask ci` reruns a cargo step once on rustc's `error[E0463]` and
/// never on anything else (`spec/harness.md` "CI").
#[test]
fn ci_retries_only_missing_crates_once() {
    let e0463 = "   Compiling kiln_sema v0.0.1\n\
                 error[E0463]: can't find crate for `kiln_ast`\n \
                 --> crates/kiln_sema/src/lib.rs:3:1\n";
    assert!(ci_should_retry(e0463, false));
    assert!(!ci_should_retry(e0463, true), "only one retry");
    assert!(ci_should_retry("warning: x\n  error[E0463]: can't find crate for `std`\n", false));
    for other in [
        "",
        "error[E0425]: cannot find value `x` in this scope\n",
        "error: could not compile `kiln_sema`\n",
        "test foo ... FAILED\n",
        // Only rustc's diagnostic line counts, not a mention of it.
        "note: the test checks that error[E0463] is retried\n",
        "Diff in xtask/src/main.rs: \"error[E0463]\"\n",
    ] {
        assert!(!ci_should_retry(other, false), "{other:?}");
    }
}

#[test]
fn ci_gate_honours_failure_counts() {
    let mk = |status| TestResult {
        name: "tests/conformance/x.cpp".into(),
        status,
        reason: None,
        details: String::new(),
        log: Vec::new(),
        updated: false,
        advisory: None,
        gcc_compared: false,
        host_retry: None,
        elapsed: Duration::ZERO,
    };
    let ran = |statuses: &[Status]| {
        let results: Vec<TestResult> = statuses.iter().map(|&s| mk(s)).collect();
        CorpusOutcome::of(&Ok(results), Duration::from_millis(1250))
    };
    let clean = ran(&[Status::Pass, Status::Pass, Status::XFail, Status::Skip]);
    assert!(clean.passes());
    assert_eq!(
        clean.line(),
        "test result: ok. 2 passed; 0 failed; 1 xfail; 0 xpass; 1 skipped; 0 errors; 0 killed; 4 tests in 1.25s"
    );
    for bad in [Status::Fail, Status::XPass, Status::Error] {
        let run = ran(&[Status::Pass, Status::XFail, bad]);
        assert!(!run.passes(), "{bad:?} must fail the gate");
        assert!(run.line().starts_with("test result: FAILED."), "{}", run.line());
        // One bad run fails ci whichever side it is on.
        assert!(!ci_corpus_passes(&[clean.clone(), run.clone()]), "{bad:?}");
        assert!(!ci_corpus_passes(&[run.clone(), clean.clone()]), "{bad:?}");
    }
    let infra = CorpusOutcome::of(&Err("cargo build -p kiln_driver failed".into()), Duration::ZERO);
    assert!(!infra.passes());
    assert_eq!(infra.line(), "error: cargo build -p kiln_driver failed");
    assert!(!ci_corpus_passes(&[clean.clone(), infra]));

    let skipped = CorpusOutcome::Skipped("--quick".into());
    assert!(skipped.passes());
    assert_eq!(skipped.line(), "skipped (--quick)");
    assert!(ci_corpus_passes(&[skipped.clone(), clean.clone()]));
    assert!(!ci_corpus_passes(&[skipped, ran(&[Status::XPass])]));
    assert!(ci_corpus_passes(&[clean.clone(), clean]));
}

/// `--meta-header` and `meta-header: skip` (spec/harness.md
/// "Header-differential mode").
#[test]
fn bmi_kind_option() {
    assert_eq!(parse_args(strings(&["--bmi-kind", "1"])).unwrap().unwrap().bmi_kind, Some(1));
    assert_eq!(parse_args(strings(&["--bmi-kind=2"])).unwrap().unwrap().bmi_kind, Some(2));
    assert!(parse_args(strings(&["--bmi-kind", "3"])).is_err());
    assert!(parse_args(strings(&["--bmi-kind"])).is_err());
    let o = parse_args(strings(&["--bmi-image"])).unwrap().unwrap();
    assert_eq!((o.bmi_kind, o.bmi_image), (Some(2), true));
    assert!(parse_args(strings(&["--bmi-image", "--bmi-kind", "1"])).is_err());
}

#[test]
fn pch_diff_option() {
    use crate::util::pch_diff::PchDiff;
    let o = |a: &[&str]| parse_args(strings(a)).unwrap().unwrap().pch_diff;
    assert_eq!(o(&["--pch-diff", "replay"]), Some(PchDiff::Replay));
    assert_eq!(o(&["--pch-diff=snapshot"]), Some(PchDiff::Snapshot));
    assert!(parse_args(strings(&["--pch-diff", "image"])).is_err());
    assert!(parse_args(strings(&["--pch-diff", "load"])).is_err());
    assert!(parse_args(strings(&["--pch-diff", "check"])).is_err());
    let r = parse_args(strings(&["--pch-diff=snapshot", "--pch-diff-require-restore"]));
    assert!(r.unwrap().unwrap().pch_require_restore);
}

#[test]
fn meta_header_mode_selection() {
    let o = parse_args(strings(&["--meta-header"])).unwrap().unwrap();
    assert!(o.meta_header);
    assert!(parse_args(strings(&["--meta-header=1"])).is_err());

    let spec = |src: &str| directives::parse(src, directives::Lang::Cxx).unwrap();
    let skip = |src: &str| runner::meta_header_skip(&spec(src), src);
    let head = "//@ expect: compile-ok\n#include \"kiln_meta.h\"\n";
    assert_eq!(skip(head), None);
    assert_eq!(skip(&format!("{head}auto x = __kiln_data_members<^^int>();\n")), None);
    assert_eq!(
        skip("//@ expect: compile-ok\nint x;\n").as_deref(),
        Some("meta-header mode: does not include kiln_meta.h")
    );
    assert_eq!(
        skip("//@ expect: compile-ok\n//@ meta-header: skip wording names a signature\n#include \"kiln_meta.h\"\n")
            .as_deref(),
        Some("meta-header mode: wording names a signature")
    );
    assert_eq!(
        skip(&format!("{head}auto r = __kiln_define_member(a, b, \"m\");\n")).as_deref(),
        Some("meta-header mode: uses the kiln extension `__kiln_define_member`")
    );
    assert_eq!(
        skip(&format!("{head}auto n = name_of(^^int);\n")).as_deref(),
        Some("meta-header mode: uses the kiln extension `name_of`")
    );
    assert_eq!(skip(&format!("{head}auto n = my_name_of(^^int);\n")), None);
    assert_eq!(
        skip("//@ expect: compile-ok\n//@ args: -stdlib=libc++\n#include \"kiln_meta_traits.h\"\n")
            .as_deref(),
        Some("meta-header mode: the test does not use libstdc++")
    );
    assert!(skip("//@ expect: ast\n#include \"kiln_meta.h\"\n").is_some());
}

/// `--debug-sweep` (spec/harness.md "Debug-info sweep").
#[test]
fn debug_sweep_mode_selection() {
    let o = parse_args(strings(&["--debug-sweep", "tests/conformance"])).unwrap().unwrap();
    assert!(o.debug_sweep);
    assert!(parse_args(strings(&["--debug-sweep=1"])).is_err());
    let skip = |src: &str| {
        runner::debug_sweep_skip(&directives::parse(src, directives::Lang::Cxx).unwrap())
    };
    for kind in ["compile-ok", "run", "ir", "layout", "vtables"] {
        assert_eq!(skip(&format!("//@ expect: {kind}\n")), None, "{kind}");
    }
    assert_eq!(
        skip("//@ expect: compile-fail\n").as_deref(),
        Some("not swept (`expect: compile-fail`, `--debug-sweep`)")
    );
    assert!(skip("//@ expect: ast\n").is_some());
    assert!(skip("//@ expect: pp\n").is_some());
}

/// `--written-ref-keys-sweep` (WP-4804, WP-4812).
#[test]
fn written_ref_keys_sweep_mode_selection() {
    let o =
        parse_args(strings(&["--written-ref-keys-sweep", "tests/conformance"])).unwrap().unwrap();
    assert!(o.written_ref_keys_sweep);
    assert!(parse_args(strings(&["--written-ref-keys-sweep=1"])).is_err());
    let skip = |src: &str| {
        runner::written_ref_keys_sweep_skip(
            &directives::parse(src, directives::Lang::Cxx).unwrap(),
            src,
            22,
        )
    };
    for kind in ["compile-ok", "compile-fail", "run", "ir", "layout", "vtables", "ast", "cfg"] {
        assert_eq!(skip(&format!("//@ expect: {kind}\n")), None, "{kind}");
    }
    assert!(skip("//@ expect: pp\n").is_some());
    assert_eq!(skip("//@ verify\n// expected-no-diagnostics\n"), None);
    assert_eq!(skip("//@ verify\n// expected-warning {{unused}}\n"), None);
    assert_eq!(skip("//@ verify\n// expected-error {{bad}}\n"), None);
    assert_eq!(skip("//@ verify\n// expected-error@+1 {{bad}}\n"), None);
    assert_eq!(skip("//@ verify\n// expected-fatal {{boom}}\n"), None);
    assert_eq!(skip("//@ expect: compile-ok\n//@ as-header-unit\n"), None);
    assert_eq!(skip("//@ expect: compile-fail\n//@ as-header-unit\n"), None);
    assert!(skip("//@ xfail(kiln): known gap\n").is_some());
    assert!(skip("//@ requires: clang<22\n").is_some());
    assert_eq!(skip("//@ requires: clang>=22\n"), None);
    let plain_src = "//@ expect: compile-ok\nint x;\n";
    let plain_spec = directives::parse(plain_src, directives::Lang::Cxx).unwrap();
    assert_eq!(
        runner::keys_sweep_compile_timeout(Duration::from_secs(60), &plain_spec, plain_src),
        Duration::from_secs(60),
    );
    let std_src = "//@ expect: compile-ok\nimport std;\n";
    let std_spec = directives::parse(std_src, directives::Lang::Cxx).unwrap();
    assert_eq!(
        runner::keys_sweep_compile_timeout(Duration::from_secs(60), &std_spec, std_src),
        Duration::from_secs(300),
    );
    assert_eq!(
        runner::keys_sweep_compile_timeout(Duration::from_secs(420), &std_spec, std_src),
        Duration::from_secs(420),
    );
    let hu_src = "//@ expect: compile-ok\n//@ header-unit: \"Inputs/hu.h\"\n";
    let hu_spec = directives::parse(hu_src, directives::Lang::Cxx).unwrap();
    assert_eq!(
        runner::keys_sweep_compile_timeout(Duration::from_secs(60), &hu_spec, hu_src),
        Duration::from_secs(300),
    );
}

/// `--written-ref-keys-sweep` diagnostic parity check (WP-4827).
#[test]
fn written_ref_keys_sweep_diag_diff() {
    let one_err = "\
t.cpp:3:19: error: 'X' is a private member of 'Priv'
    3 | template<class T> using A = typename Wrap<typename T::X>::type;
      |                   ^
t.cpp:1:18: note: implicitly declared private here
1 error generated.
";
    let two_errs = format!("{one_err}{one_err}");
    // Identical diagnostics and exit status match (ignoring snippet/summary lines).
    assert_eq!(runner::keys_sweep_diag_diff(one_err, one_err, false, false), None);
    let stripped_snippet = "\
t.cpp:3:19: error: 'X' is a private member of 'Priv'
t.cpp:1:18: note: implicitly declared private here
";
    assert_eq!(runner::keys_sweep_diag_diff(one_err, stripped_snippet, false, false), None);

    // Duplicate identical diagnostic under keys-on (multiplicity drift) fails.
    let dup = runner::keys_sweep_diag_diff(one_err, &two_errs, false, false)
        .expect("duplicate error must fail");
    assert!(dup.contains("keys-off ok=false diags=2, keys-on ok=false diags=4"), "{dup}");

    // Exit-status drift fails even if stderr has no parsed diagnostics.
    let exit_drift =
        runner::keys_sweep_diag_diff("", "", true, false).expect("exit drift must fail");
    assert!(
        exit_drift.contains("keys-off ok=true diags=0, keys-on ok=false diags=0"),
        "{exit_drift}"
    );

    // Changed message or location fails.
    let other_msg = "\
t.cpp:3:19: error: 'Y' is a private member of 'Priv'
t.cpp:1:18: note: implicitly declared private here
";
    assert!(runner::keys_sweep_diag_diff(one_err, other_msg, false, false).is_some());
    let other_loc = "\
t.cpp:4:19: error: 'X' is a private member of 'Priv'
t.cpp:1:18: note: implicitly declared private here
";
    assert!(runner::keys_sweep_diag_diff(one_err, other_loc, false, false).is_some());
}

/// A `keys_sweep_ratchet` run at `level` under `root`: `(test, count)` of the
/// swept tests of `tests/conformance`, the skipped ones, and whether the host
/// has CI's headers.
fn ratchet_run(
    root: &Path,
    opts: &Options,
    level: u32,
    swept: &[(&str, u64)],
    skipped: &[&str],
    ci: bool,
) -> (Vec<String>, String) {
    use crate::written_refs::{CensusReport, PerTestCounts, SweepHeaders};
    const REASON: &str = "unrecorded-selection";
    let result = |t: &str, status| TestResult {
        name: format!("tests/conformance/{t}.cpp"),
        status,
        reason: (status == Status::Skip).then(|| "needs GCC's libstdc++".to_owned()),
        details: String::new(),
        log: Vec::new(),
        updated: false,
        advisory: None,
        gcc_compared: false,
        host_retry: None,
        elapsed: Duration::ZERO,
    };
    let mut rep = CensusReport { files: swept.len() as u64, ..CensusReport::default() };
    let mut counts = PerTestCounts::new();
    let mut results: Vec<TestResult> = skipped.iter().map(|t| result(t, Status::Skip)).collect();
    for (t, n) in swept {
        *rep.place_incomplete_by_reason.entry(REASON.to_owned()).or_default() += n;
        let of_test = if *n == 0 { None } else { Some((REASON.to_owned(), *n)) };
        counts.insert(format!("tests/conformance/{t}.cpp"), of_test.into_iter().collect());
        results.push(result(t, Status::Pass));
    }
    let headers = || SweepHeaders {
        libcxx: Some(if ci { 190_107 } else { 220_108 }),
        libstdcxx: Some(14),
        gcc: Some("g++ (GCC) 16.1.0".to_owned()),
    };
    let mut text = String::new();
    let errs = keys_sweep_ratchet(root, opts, level, &results, &rep, &counts, &headers, &mut text);
    (errs, text)
}

/// A line of the per-test file for `ratchet_run`.
fn ratchet_line(t: &str, n: u64) -> String {
    format!("tests/conformance/{t}.cpp unrecorded-selection={n}\n")
}

/// A scratch root `name` whose per-test file is `file`.
fn ratchet_root(name: &str, file: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("xtask-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("tests/conformance/d")).unwrap();
    std::fs::create_dir_all(root.join("tests/written_refs_census")).unwrap();
    std::fs::write(crate::written_refs::KeysSweepPerTest::path(&root), file).unwrap();
    root
}

/// WP-6400: the command's keys-sweep check over a shard, a filtered run and
/// the full run. The per-test lines are the only ceilings, so a shard fails
/// on a rise in one test, on a swept test without a line, and on a listed
/// test it selected but did not sweep, each with what to paste or what is
/// missing; its small total is compared with nothing. A loose ceiling is
/// printed with its line and fails nothing.
#[test]
fn keys_sweep_ratchet_checks_each_shard_in_full() {
    use crate::written_refs::KeysSweepPerTest;
    let arch = std::env::consts::ARCH;
    let line = ratchet_line;
    let file = format!("[{arch}]\n{}{}{}", line("a", 500), line("b", 5), line("z", 7));
    let root = ratchet_root("keys-ratchet", &file);

    let shard = Options {
        shard: Some(Shard { index: 1, count: 6 }),
        paths: vec![root.join("tests/conformance")],
        ..Options::default()
    };
    let filtered = Options { shard: None, filter: Some("a".to_owned()), ..shard.clone() };
    let full = Options { shard: None, ..shard.clone() };
    let level = std::cell::Cell::new(22);
    let run = |opts: &Options, swept: &[(&str, u64)], skipped: &[&str], ci: bool| {
        ratchet_run(&root, opts, level.get(), swept, skipped, ci)
    };

    // At the ceilings; z is another shard's and is not asked for.
    let (errs, text) = run(&shard, &[("a", 500), ("b", 5)], &[], true);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(text.contains("2 test(s) checked, 0 rise(s), 0 ceiling(s)"), "{text}");
    assert!(!text.contains("can be lowered"), "{text}");

    // One key more in one test fails its shard, though the shard's total is
    // below the suite's.
    let (errs, _) = run(&shard, &[("a", 400), ("b", 6)], &[], true);
    assert!(errs.iter().any(|e| e.contains("tests/conformance/b.cpp")), "{errs:?}");
    assert_eq!(errs.last().unwrap(), line("b", 6).trim_end());
    assert!(!errs.iter().any(|e| e.contains("missing header set")), "{errs:?}");
    // The same on a host with libc++ 22 says which headers are missing.
    let (errs, _) = run(&shard, &[("a", 400), ("b", 6)], &[], false);
    assert!(errs.last().unwrap().starts_with("missing header set: libc++ 19"), "{errs:?}");

    // Swept without a line: fails with the line to paste, in any run.
    for opts in [&shard, &filtered] {
        let (errs, _) = run(opts, &[("a", 500), ("new", 1)], &[], true);
        assert!(
            errs.contains(&format!(
                "add to [{arch}] in tests/written_refs_census/keys-sweep-per-test.txt:"
            )),
            "{errs:?}"
        );
        assert_eq!(errs.last().unwrap(), line("new", 1).trim_end());
    }

    // Listed, selected, not swept: the shard fails, a filtered run does not.
    let (errs, _) = run(&shard, &[("a", 500)], &["b"], true);
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert!(errs[0].contains("tests/conformance/b.cpp") && errs[0].contains("SKIP"), "{errs:?}");
    assert!(run(&filtered, &[("a", 500)], &["b"], true).0.is_empty());
    // Also when the shard swept nothing at all.
    assert_eq!(run(&shard, &[], &["a", "b"], true).0.len(), 3);
    // The full run also misses z, which it did not select.
    let (errs, _) = run(&full, &[("a", 500), ("b", 5)], &[], true);
    assert!(errs[0].contains("tests/conformance/z.cpp"), "{errs:?}");

    // Below a ceiling: printed with the line to paste, no failure.
    let (errs, text) = run(&shard, &[("a", 460), ("b", 0)], &[], true);
    assert!(errs.is_empty(), "{errs:?}");
    assert!(text.contains("2 ceiling(s) above the count, by 45 key(s) in all"), "{text}");
    assert!(text.contains(&line("a", 460)), "{text}");
    assert!(text.contains("tests/conformance/b.cpp (remove the line"), "{text}");

    // At level 19 no line applies: a rise, a new test and a listed test that
    // was skipped fail neither a shard nor the full run (WP-6250); a line
    // says why.
    level.set(19);
    for opts in [&shard, &full] {
        let (errs, text) = run(opts, &[("a", 501), ("new", 1)], &["b"], true);
        assert!(errs.is_empty(), "{errs:?}");
        assert!(text.contains("level 22 counts; not applied at level 19"), "{text}");
        assert!(!text.contains("per-test ratchet"), "{text}");
    }
    // The full run must still sweep something; a part of it may select only
    // tests the level skips.
    assert_eq!(
        run(&full, &[], &["a", "b"], true).0,
        ["written-ref-keys-sweep: no test was swept at level 19"]
    );
    for opts in [&shard, &filtered] {
        assert_eq!(run(opts, &[], &["a", "b"], true).0, Vec::<String>::new());
    }
    level.set(22);

    // A full `--update` lowers a, drops z, which is gone, and keeps the line
    // of b, which it selected but did not sweep; for b it still fails.
    let update = Options { update: true, ..full };
    let (errs, _) = run(&update, &[("a", 460)], &["b"], true);
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert!(errs[0].contains("tests/conformance/b.cpp"), "{errs:?}");
    let written = std::fs::read_to_string(KeysSweepPerTest::path(&root)).unwrap();
    let section = written.split_once(&format!("[{arch}]\n")).unwrap().1;
    assert_eq!(section, format!("{}{}", line("a", 460), line("b", 5)));
    let _ = std::fs::remove_dir_all(&root);
}

/// WP-6400: `--update` of a part of the suite (a path, a filter, a shard)
/// rewrites the lines of the tests it swept and no other: not those it did
/// not select, not the one it selected and skipped, not another
/// architecture's. Only the full run drops the line of a test it did not
/// select, which is then gone.
#[test]
fn keys_sweep_partial_update_keeps_the_other_lines() {
    let arch = std::env::consts::ARCH;
    let line = ratchet_line;
    let other = format!("\n[zz-other]\n{}{}", line("a", 9), line("gone", 9));
    let section = |a: &str, new: &str, gone: &str| {
        let kept = format!("{}{}", line("b", 5), line("d/c", 7));
        format!("[{arch}]\n{a}{kept}{gone}{new}{other}")
    };
    let gone = line("gone", 3);
    let root = ratchet_root("keys-partial-update", "");
    let path = crate::written_refs::KeysSweepPerTest::path(&root);
    let written = |opts: &Options, swept: &[(&str, u64)], skipped: &[&str]| {
        std::fs::write(&path, section(&line("a", 500), "", &gone)).unwrap();
        let (errs, _) = ratchet_run(&root, opts, 22, swept, skipped, true);
        let text = std::fs::read_to_string(&path).unwrap();
        (errs, text[text.find('[').unwrap()..].to_owned())
    };
    let conf = root.join("tests/conformance");
    let full = Options { update: true, paths: vec![conf.clone()], ..Options::default() };
    let shard = Some(Shard { index: 1, count: 6 });
    let parts = [
        Options { paths: vec![conf.join("a.cpp"), conf.join("new.cpp")], ..full.clone() },
        Options { paths: vec![conf.join("d")], ..full.clone() },
        Options { filter: Some("a".to_owned()), ..full.clone() },
        Options { filter: Some("a".to_owned()), paths: Vec::new(), ..full.clone() },
        Options { shard, ..full.clone() },
        Options { shard, paths: Vec::new(), ..full.clone() },
    ];
    for opts in &parts {
        let (errs, text) = written(opts, &[("a", 460), ("new", 1)], &[]);
        assert_eq!(errs, Vec::<String>::new(), "{opts:?}");
        assert_eq!(text, section(&line("a", 460), &line("new", 1), &gone), "{opts:?}");
        // A swept test whose keys are gone loses its line, a skipped one not.
        let (_, text) = written(opts, &[("a", 0), ("new", 1), ("d/c", 7)], &["b"]);
        assert_eq!(text, section("", &line("new", 1), &gone), "{opts:?}");
    }
    let all = [("a", 460), ("b", 5), ("d/c", 7), ("new", 1)];
    for opts in [&full, &Options { paths: Vec::new(), ..full.clone() }] {
        let (errs, text) = written(opts, &all, &[]);
        assert_eq!(errs, Vec::<String>::new());
        assert_eq!(text, section(&line("a", 460), &line("new", 1), ""), "`gone` is pruned");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// WP-6400: when every listed test a shard or the full run swept counts 0,
/// the census is what broke: the run fails, and `--update` leaves the file as
/// it was. A run over a path or a filter prints it and goes on: `--update`
/// drops the lines of tests that a cure has left without a key. One key in
/// one listed test, or a run without a listed test, is no such case.
#[test]
fn keys_sweep_that_counts_nothing_fails() {
    let arch = std::env::consts::ARCH;
    let (a, b, c) = (ratchet_line("a", 500), ratchet_line("b", 5), ratchet_line("c", 3));
    let file = format!("[{arch}]\n{a}{b}{c}");
    let root = ratchet_root("keys-all-zero", &file);
    let path = crate::written_refs::KeysSweepPerTest::path(&root);
    let conf = root.join("tests/conformance");
    let full = Options { paths: vec![conf.clone()], ..Options::default() };
    let shard = Options { shard: Some(Shard { index: 1, count: 6 }), ..full.clone() };
    let by_path = Options { paths: vec![conf.join("a.cpp"), conf.join("b.cpp")], ..full.clone() };
    let filtered = Options { filter: Some("a".to_owned()), ..full.clone() };
    for (opts, whole) in [(full, true), (shard, true), (by_path, false), (filtered, false)] {
        for update in [false, true] {
            let opts = Options { update, ..opts.clone() };
            // The failures, the output and the file after a run.
            let run = |swept: &[(&str, u64)]| {
                std::fs::write(&path, &file).unwrap();
                let (errs, text) = ratchet_run(&root, &opts, 22, swept, &[], true);
                (errs, text, std::fs::read_to_string(&path).unwrap())
            };
            let (errs, text, after) = run(&[("a", 0), ("b", 0), ("new", 0)]);
            if whole {
                assert_eq!(errs.len(), 1, "{errs:?}");
                assert!(errs[0].contains("all 2 test(s) this run swept that"), "{errs:?}");
                assert_eq!(after, file, "update: {update}");
            } else {
                assert_eq!(errs, Vec::<String>::new());
                assert!(
                    text.contains("2 listed test(s) swept, their counts are all 0: "),
                    "{text}"
                );
                assert!(update || after == file);
                assert!(!update || after.ends_with(&format!("\n[{arch}]\n{c}")), "{after}");
            }
            for swept in [&[("new", 0)], &[("a", 1), ("b", 0)][..]] {
                let (errs, text, _) = run(swept);
                assert!(!errs.iter().any(|e| e.contains("count 0")), "{errs:?}");
                assert!(!text.contains("counts are all 0"), "{text}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// WP-4834: `--written-ref-keys-sweep` compares full diagnostics on well-formed
/// tests (compile-ok, run, ir), so a keys-on-only warning fails the sweep.
#[cfg(unix)]
#[test]
fn written_ref_keys_sweep_well_formed_warning_drift_fails() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("xtask-keys-sweep-wf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let kiln = dir.join("kiln++");
    let script = r#"#!/bin/sh
if [ "$1" = --version ]; then
    echo 'kiln version test'
    exit 0
fi
keys=0
src=""
for a in "$@"; do
    case "$a" in
        -fkiln-written-ref-keys) keys=1 ;;
        *.cpp) src="$a" ;;
    esac
done
if [ "$keys" = 1 ]; then
    [ "${KILN_VERIFY_WRITTEN_REFS-}" = 1 ] || { echo "kiln++: error: missing KILN_VERIFY_WRITTEN_REFS" >&2; exit 1; }
else
    [ -z "${KILN_VERIFY_WRITTEN_REFS+x}" ] || { echo "kiln++: error: unexpected KILN_VERIFY_WRITTEN_REFS" >&2; exit 1; }
fi
case "$src" in
    *warn_ok.cpp|*warn_run.cpp|*warn_ir.cpp)
        if [ "$keys" = 1 ]; then
            echo "$src:3:5: warning: 'old_fn' is deprecated [-Wdeprecated-declarations]" >&2
        fi
        ;;
    *clean_warn.cpp)
        echo "$src:3:5: warning: unused variable 'v' [-Wunused-variable]" >&2
        ;;
esac
exit 0
"#;
    std::fs::write(&kiln, script).unwrap();
    std::fs::set_permissions(&kiln, std::fs::Permissions::from_mode(0o755)).unwrap();

    let files = [
        ("clean_ok.cpp", "//@ expect: compile-ok\nint x;\n"),
        ("clean_warn.cpp", "//@ expect: run\nint main() { int v; return 0; }\n"),
        ("warn_ok.cpp", "//@ expect: compile-ok\nint x;\n"),
        ("warn_run.cpp", "//@ expect: run\nint main() { return 0; }\n"),
        ("warn_ir.cpp", "//@ expect: ir\n//@ args: -O1\nint f() { return 0; }\n"),
    ];
    let mut paths = Vec::new();
    for (name, body) in files {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        paths.push(p);
    }

    let opts = Options {
        compiler: Some(kiln),
        no_gcc: true,
        written_ref_keys_sweep: true,
        jobs: Some(1),
        paths,
        ..Options::default()
    };
    let results = execute(&opts).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let find = |suffix: &str| {
        results
            .iter()
            .find(|r| r.name.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing {suffix}"))
    };
    assert_eq!(find("clean_ok.cpp").status, Status::Pass, "{}", report(&results));
    assert_eq!(find("clean_warn.cpp").status, Status::Pass, "{}", report(&results));
    for name in ["warn_ok.cpp", "warn_run.cpp", "warn_ir.cpp"] {
        let r = find(name);
        assert_eq!(r.status, Status::Fail, "{name} should fail on keys-on warning drift");
        assert!(
            r.details.contains("diagnostics drifted with -fkiln-written-ref-keys")
                && r.details.contains("'old_fn' is deprecated"),
            "{name}: {}",
            r.details
        );
    }
}

#[cfg(unix)]
const KEYS_SWEEP_PRODUCER_FAKE_KILN: &str = r#"#!/bin/sh
if [ "$1" = --version ]; then
    echo 'kiln version test'
    exit 0
fi
LOG='__LOG__'
keys=0
out=""
src=""
prev=""
inputs=""
for a in "$@"; do
    if [ "$prev" = "-o" ]; then
        out="$a"
        prev=""
        continue
    fi
    if [ "$prev" = "-include-pch" ]; then
        inputs="$inputs $a"
        prev=""
        continue
    fi
    case "$a" in
        -o|-include-pch) prev="$a" ;;
        -fkiln-written-ref-keys) keys=1 ;;
        -fmodule-file=*=*) inputs="$inputs ${a#-fmodule-file=*=}" ;;
        -fmodule-file=*) inputs="$inputs ${a#-fmodule-file=}" ;;
        *.cpp|*.cppm|*.h) src="$a" ;;
    esac
done
if [ "$keys" = 1 ]; then
    [ "${KILN_VERIFY_WRITTEN_REFS-}" = 1 ] || { echo "kiln++: error: missing KILN_VERIFY_WRITTEN_REFS" >&2; exit 1; }
    want="KEYS_ON"
else
    [ -z "${KILN_VERIFY_WRITTEN_REFS+x}" ] || { echo "kiln++: error: unexpected KILN_VERIFY_WRITTEN_REFS" >&2; exit 1; }
    want="KEYS_OFF"
fi
echo "keys=$keys src=$src out=$out inputs=$inputs" >> "$LOG"
# Verify every imported BMI / PCH matches the current pass and was not reused
# across keys-on and keys-off.
saw_tainted=0
for f in $inputs; do
    if [ ! -f "$f" ]; then
        echo "kiln++: error: missing artifact $f" >&2
        exit 1
    fi
    tag=$(cat "$f")
    if [ "$tag" = "KEYS_ON_TAINTED" ]; then
        saw_tainted=1
        if [ "$keys" = 0 ]; then
            echo "kiln++: error: keys-off consumer reused keys-on BMI $f" >&2
            exit 1
        fi
    elif [ "$tag" != "$want" ]; then
        echo "kiln++: error: artifact $f had $tag but pass wants $want" >&2
        exit 1
    fi
done
if [ -n "$out" ]; then
    if [ "$keys" = 0 ]; then
        sibling=$(printf '%s' "$out" | sed 's|/keys-off/|/keys-on/|')
        if [ "$sibling" = "$out" ] || [ ! -f "$sibling" ]; then
            echo "kiln++: error: keys-off artifact $out not isolated from keys-on ($sibling)" >&2
            exit 1
        fi
    fi
    case "$src" in
        *tainted.cppm)
            if [ "$keys" = 1 ]; then
                printf 'KEYS_ON_TAINTED' > "$out"
            else
                printf 'KEYS_OFF' > "$out"
            fi
            ;;
        *)
            printf '%s' "$want" > "$out"
            ;;
    esac
fi
case "$src" in
    *warn_mod.cppm)
        if [ "$keys" = 1 ]; then
            echo "$src:1:1: warning: module producer keys-on drift [-Wdeprecated-declarations]" >&2
        fi
        ;;
    *warn_hu.h)
        if [ "$keys" = 1 ]; then
            echo "$src:1:1: warning: header-unit producer keys-on drift [-Wdeprecated-declarations]" >&2
        fi
        ;;
    *warn_pch.h)
        if [ "$keys" = 1 ]; then
            echo "$src:1:1: warning: pch producer keys-on drift [-Wdeprecated-declarations]" >&2
        fi
        ;;
    *tainted_consumer.cpp)
        if [ "$saw_tainted" = 1 ]; then
            echo "$src:5:1: warning: consumer saw tainted keys-on BMI [-Wdeprecated-declarations]" >&2
        fi
        ;;
esac
exit 0
"#;

#[cfg(unix)]
fn write_keys_sweep_producer_fake_kiln(kiln: &Path, log_file: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let script = KEYS_SWEEP_PRODUCER_FAKE_KILN.replace("__LOG__", &log_file.to_string_lossy());
    std::fs::write(kiln, script).unwrap();
    std::fs::set_permissions(kiln, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// WP-4834: `--written-ref-keys-sweep` rebuilds header-unit, module, and PCH
/// producers keys-off in a separate scratch directory, compares producer
/// diagnostics keys-on vs keys-off, and passes keys-off BMIs/PCHs to the
/// keys-off consumer (never reusing keys-on BMIs).
#[cfg(unix)]
#[test]
#[allow(clippy::too_many_lines, reason = "end-to-end fixture verifying multi-TU producer drift")]
fn written_ref_keys_sweep_producer_drift_and_keys_off_bmi_isolation() {
    let dir = std::env::temp_dir().join(format!("xtask-keys-sweep-prod-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let inputs = dir.join("Inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    let log_file = dir.join("invocations.log");
    let kiln = dir.join("kiln++");
    write_keys_sweep_producer_fake_kiln(&kiln, &log_file);

    for (name, body) in [
        ("ok_hu.h", "inline int hu_v = 1;\n"),
        ("warn_hu.h", "inline int warn_hu_v = 1;\n"),
        ("mod_a.cppm", "export module mod_a; export int a() { return 1; }\n"),
        (
            "mod_b_part.cppm",
            "export module mod_b:part; import mod_a; export int bp() { return a(); }\n",
        ),
        ("mod_b.cppm", "export module mod_b; export import :part;\n"),
        ("warn_mod.cppm", "export module warn_mod; export int w() { return 1; }\n"),
        ("tainted.cppm", "export module tainted; export int t() { return 1; }\n"),
        ("ok_pch.h", "inline int pch_v = 1;\n"),
        ("warn_pch.h", "inline int warn_pch_v = 1;\n"),
    ] {
        std::fs::write(inputs.join(name), body).unwrap();
    }

    let cases = [
        (
            "clean_chain.cpp",
            "//@ expect: run\n\
             //@ std: c++20\n\
             //@ header-unit: \"Inputs/ok_hu.h\"\n\
             //@ module: mod_a=Inputs/mod_a.cppm\n\
             //@ module: mod_b:part=Inputs/mod_b_part.cppm\n\
             //@ module: mod_b=Inputs/mod_b.cppm\n\
             //@ pch: Inputs/ok_pch.h\n\
             int main() { return 0; }\n",
        ),
        (
            "mod_prod_drift.cpp",
            "//@ expect: run\n\
             //@ std: c++20\n\
             //@ module: warn_mod=Inputs/warn_mod.cppm\n\
             int main() { return 0; }\n",
        ),
        (
            "hu_prod_drift.cpp",
            "//@ expect: compile-ok\n\
             //@ two-step\n\
             //@ std: c++20\n\
             //@ header-unit: \"Inputs/warn_hu.h\"\n\
             int x;\n",
        ),
        (
            "pch_prod_drift.cpp",
            "//@ expect: compile-ok\n\
             //@ pch: Inputs/warn_pch.h\n\
             int x;\n",
        ),
        (
            "tainted_consumer.cpp",
            "//@ expect: compile-ok\n\
             //@ two-step\n\
             //@ std: c++20\n\
             //@ module: tainted=Inputs/tainted.cppm\n\
             int x;\n",
        ),
    ];
    let mut paths = Vec::new();
    for (name, body) in cases {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        paths.push(p);
    }

    let opts = Options {
        compiler: Some(kiln),
        no_gcc: true,
        written_ref_keys_sweep: true,
        jobs: Some(1),
        paths,
        ..Options::default()
    };
    let results = execute(&opts).unwrap();
    let log = std::fs::read_to_string(&log_file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let find = |suffix: &str| {
        results
            .iter()
            .find(|r| r.name.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing {suffix}"))
    };

    // Clean multi-TU chain passes, and keys-on/keys-off artifacts stayed isolated.
    assert_eq!(find("clean_chain.cpp").status, Status::Pass, "{}", report(&results));
    assert!(
        log.lines().any(|l| l.contains("keys=1") && l.contains("keys-on/mod_b.pcm")),
        "keys-on module BMI should be built in keys-on/:\n{log}"
    );
    assert!(
        log.lines().any(|l| l.contains("keys=0") && l.contains("keys-off/mod_b.pcm")),
        "keys-off module BMI should be built in keys-off/:\n{log}"
    );
    assert!(
        log.lines().any(|l| l.contains("keys=0")
            && l.contains("clean_chain.cpp")
            && l.contains("keys-off/hu0.pcm")
            && l.contains("keys-off/mod_a.pcm")
            && l.contains("keys-off/mod_b-part.pcm")
            && l.contains("keys-off/mod_b.pcm")
            && l.contains("keys-off/test.pch")
            && !l.contains("keys-on/")),
        "keys-off consumer must use only keys-off artifacts:\n{log}"
    );

    // Module producer drift fails and names the module.
    let mod_fail = find("mod_prod_drift.cpp");
    assert_eq!(mod_fail.status, Status::Fail, "{}", report(&results));
    assert!(
        mod_fail.details.contains("diagnostics drifted in module `warn_mod`")
            && mod_fail.details.contains("module producer keys-on drift"),
        "{}",
        mod_fail.details
    );

    // Header-unit producer drift fails and names the header unit.
    let hu_fail = find("hu_prod_drift.cpp");
    assert_eq!(hu_fail.status, Status::Fail, "{}", report(&results));
    assert!(
        hu_fail.details.contains("diagnostics drifted in header unit \"Inputs/warn_hu.h\"")
            && hu_fail.details.contains("header-unit producer keys-on drift"),
        "{}",
        hu_fail.details
    );

    // PCH producer drift fails and names the precompiled header.
    let pch_fail = find("pch_prod_drift.cpp");
    assert_eq!(pch_fail.status, Status::Fail, "{}", report(&results));
    assert!(
        pch_fail.details.contains("diagnostics drifted in precompiled header `Inputs/warn_pch.h`")
            && pch_fail.details.contains("pch producer keys-on drift"),
        "{}",
        pch_fail.details
    );

    // Consumer drift caused purely by a keys-on BMI (with no producer diags)
    // fails because the keys-off consumer imports the keys-off BMI.
    let taint_fail = find("tainted_consumer.cpp");
    assert_eq!(taint_fail.status, Status::Fail, "{}", report(&results));
    assert!(
        taint_fail.details.contains("diagnostics drifted with -fkiln-written-ref-keys")
            && taint_fail.details.contains("consumer saw tainted keys-on BMI"),
        "{}",
        taint_fail.details
    );
}

#[cfg(unix)]
const KEYS_SWEEP_UNIT_FAKE_KILN: &str = r#"#!/bin/sh
if [ "$1" = --version ]; then
    echo 'kiln version test'
    exit 0
fi
keys=0
out=""
src=""
inputs=""
for a in "$@"; do
    case "$a" in
        -fkiln-written-ref-keys) keys=1 ;;
        -fmodule-file=*=*) inputs="$inputs ${a#-fmodule-file=*=}" ;;
        -fmodule-file=*) inputs="$inputs ${a#-fmodule-file=}" ;;
        -o) expect_out=1; continue ;;
        *)
            if [ "${expect_out:-0}" = 1 ]; then
                out="$a"
                expect_out=0
            else
                src="$a"
            fi
            ;;
    esac
done
printf 'keys=%s verify=%s args=%s\n' "$keys" "${KILN_VERIFY_WRITTEN_REFS:-0}" "$*" >> "__LOG__"
want=$([ "$keys" = 1 ] && echo "KEYS_ON" || echo "KEYS_OFF")
for f in $inputs; do
    if [ ! -f "$f" ]; then
        echo "kiln++: error: missing artifact $f" >&2
        exit 1
    fi
    tag=$(cat "$f")
    if [ "$tag" != "$want" ]; then
        echo "kiln++: error: unit reused wrong-pass BMI $f ($tag vs $want)" >&2
        exit 1
    fi
done
if [ -n "$out" ]; then
    printf '%s' "$want" > "$out"
fi
case "$src" in
    *drift_unit.cpp)
        if [ "$keys" = 1 ]; then
            echo "$src:1:1: warning: unit keys-on drift [-Wdeprecated-declarations]" >&2
        fi
        ;;
    *verifier_unit.cpp)
        if [ "${KILN_VERIFY_WRITTEN_REFS:-0}" = 1 ]; then
            echo "kiln internal check failed: synthetic unit verifier failure" >&2
            exit 1
        fi
        ;;
    *broken_unit.cpp)
        echo "$src:1:1: error: broken unit error" >&2
        exit 1
        ;;
    *foreign_unit.cpp)
        echo "kiln++: error: clang-unit must not be compiled by sweep" >&2
        exit 1
        ;;
esac
exit 0
"#;

/// WP-4910: `--written-ref-keys-sweep` compiles each non-foreign `unit:` TU
/// with `-fsyntax-only` in both keys-on and keys-off passes (preserving
/// keys-on/keys-off BMI isolation, C language flags, and skipping
/// `clang-unit:`), and fails on keys-on diagnostic drift or internal verifier
/// failures in any `unit:` file.
#[cfg(unix)]
#[test]
#[allow(clippy::too_many_lines, reason = "end-to-end fixture verifying unit: sweep behavior")]
fn written_ref_keys_sweep_unit_drift_and_verifier() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("xtask-keys-sweep-unit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let inputs = dir.join("Inputs");
    std::fs::create_dir_all(&inputs).unwrap();
    let log_file = dir.join("invocations.log");
    let kiln = dir.join("kiln++");
    let script = KEYS_SWEEP_UNIT_FAKE_KILN.replace("__LOG__", &log_file.to_string_lossy());
    std::fs::write(&kiln, script).unwrap();
    std::fs::set_permissions(&kiln, std::fs::Permissions::from_mode(0o755)).unwrap();

    for (name, body) in [
        ("m.cppm", "export module m; export int mv() { return 1; }\n"),
        ("ok_unit.cpp", "import m; int helper() { return mv(); }\n"),
        ("ok_c_unit.c", "int c_helper(void) { return 1; }\n"),
        ("foreign_unit.cpp", "int foreign_helper() { return 1; }\n"),
        ("drift_unit.cpp", "int drift_helper() { return 1; }\n"),
        ("verifier_unit.cpp", "int verify_helper() { return 1; }\n"),
        ("broken_unit.cpp", "int broken_helper() { return 1; }\n"),
    ] {
        std::fs::write(inputs.join(name), body).unwrap();
    }

    let cases = [
        (
            "clean_units.cpp",
            "//@ expect: run\n\
             //@ std: c++20\n\
             //@ module: m=Inputs/m.cppm\n\
             //@ unit: Inputs/ok_unit.cpp\n\
             //@ unit: Inputs/ok_c_unit.c\n\
             int main() { return 0; }\n",
        ),
        (
            "clang_unit_skipped.cpp",
            "//@ expect: run\n\
             //@ std: c++20\n\
             //@ clang-unit: Inputs/foreign_unit.cpp\n\
             int main() { return 0; }\n",
        ),
        (
            "unit_drift.cpp",
            "//@ expect: run\n\
             //@ std: c++20\n\
             //@ unit: Inputs/drift_unit.cpp\n\
             int main() { return 0; }\n",
        ),
        (
            "unit_verifier.cpp",
            "//@ expect: run\n\
             //@ std: c++20\n\
             //@ unit: Inputs/verifier_unit.cpp\n\
             int main() { return 0; }\n",
        ),
        (
            "unit_broken.cpp",
            "//@ expect: run\n\
             //@ std: c++20\n\
             //@ unit: Inputs/broken_unit.cpp\n\
             int main() { return 0; }\n",
        ),
    ];
    let mut paths = Vec::new();
    for (name, body) in cases {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        paths.push(p);
    }

    let opts = Options {
        compiler: Some(kiln),
        no_gcc: true,
        written_ref_keys_sweep: true,
        jobs: Some(1),
        paths,
        ..Options::default()
    };
    let results = execute(&opts).unwrap();
    let log = std::fs::read_to_string(&log_file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let find = |suffix: &str| {
        results
            .iter()
            .find(|r| r.name.ends_with(suffix))
            .unwrap_or_else(|| panic!("missing {suffix}"))
    };

    // Clean test passes: both C++ and C `unit:` files compiled keys-on and
    // keys-off with isolated module BMIs, and `clang-unit:` was skipped.
    assert_eq!(find("clean_units.cpp").status, Status::Pass, "{}", report(&results));
    assert_eq!(find("clang_unit_skipped.cpp").status, Status::Pass, "{}", report(&results));
    assert!(
        log.lines().any(|l| l.contains("keys=1 verify=1")
            && l.contains("ok_unit.cpp")
            && l.contains("-fsyntax-only")
            && l.contains("keys-on/m.pcm")
            && !l.contains("keys-off/")),
        "keys-on unit compile should use keys-on BMI:\n{log}"
    );
    assert!(
        log.lines().any(|l| l.contains("keys=0 verify=0")
            && l.contains("ok_unit.cpp")
            && l.contains("-fsyntax-only")
            && l.contains("keys-off/m.pcm")
            && !l.contains("keys-on/")),
        "keys-off unit compile should use keys-off BMI:\n{log}"
    );
    assert!(
        log.lines().any(|l| l.contains("keys=1 verify=1")
            && l.contains("ok_c_unit.c")
            && l.contains("-x c")
            && l.contains("-std=c17")),
        "C unit should compile with -x c -std=c17:\n{log}"
    );
    assert!(
        !log.contains("foreign_unit.cpp"),
        "clang-unit: must be skipped by written-ref-keys sweep:\n{log}"
    );

    // Diagnostic drift in a `unit:` TU fails and names the unit.
    let drift_fail = find("unit_drift.cpp");
    assert_eq!(drift_fail.status, Status::Fail, "{}", report(&results));
    assert!(
        drift_fail.details.contains("diagnostics drifted in unit `Inputs/drift_unit.cpp`")
            && drift_fail.details.contains("unit keys-on drift"),
        "{}",
        drift_fail.details
    );

    // Internal verifier failure in a `unit:` TU fails and names the unit.
    let verify_fail = find("unit_verifier.cpp");
    assert_eq!(verify_fail.status, Status::Fail, "{}", report(&results));
    assert!(
        verify_fail
            .details
            .contains("written-reference internal check failed on unit `Inputs/verifier_unit.cpp`"),
        "{}",
        verify_fail.details
    );

    // Matching compile error in both passes on a well-formed test's `unit:` TU
    // still fails through the well-formed unit exit-status gate.
    let broken_fail = find("unit_broken.cpp");
    assert_eq!(broken_fail.status, Status::Fail, "{}", report(&results));
    assert!(
        broken_fail.details.contains(
            "compiler failed on unit `Inputs/broken_unit.cpp` with -fkiln-written-ref-keys"
        ) && broken_fail.details.contains("broken unit error"),
        "{}",
        broken_fail.details
    );
}

/// A fake kiln in `dir` that appends each command line to the returned log,
/// writes an empty `-o` file and succeeds.
#[cfg(unix)]
fn command_logging_kiln(dir: &Path) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let (kiln, log) = (dir.join("kiln++"), dir.join("commands.log"));
    let script = r#"#!/bin/sh
if [ "$1" = --version ]; then
    echo 'kiln version test'
    exit 0
fi
printf '%s\n' "$*" >> '__LOG__'
prev=""
for a in "$@"; do
    if [ "$prev" = -o ]; then : > "$a"; fi
    prev="$a"
done
exit 0
"#;
    std::fs::write(&kiln, script.replace("__LOG__", &log.to_string_lossy())).unwrap();
    std::fs::set_permissions(&kiln, std::fs::Permissions::from_mode(0o755)).unwrap();
    (kiln, log)
}

/// WP-6250: `--written-ref-keys-sweep` runs no oracle, and still gives every
/// command (consumer, module, header unit, PCH and `unit:`, keys on and
/// off) the `-fclang-compat` level of `KILN_ORACLE`, ahead of the test's
/// `args:`.
#[cfg(unix)]
#[test]
fn written_ref_keys_sweep_passes_its_level_to_every_command() {
    for level in [19, 22] {
        let dir = std::env::temp_dir()
            .join(format!("xtask-keys-sweep-level-{level}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let inputs = dir.join("Inputs");
        std::fs::create_dir_all(&inputs).unwrap();
        let (kiln, log_file) = command_logging_kiln(&dir);
        for name in ["hu.h", "p.h", "a.cppm", "b.cppm", "u.cpp", "u.c"] {
            std::fs::write(inputs.join(name), "").unwrap();
        }
        let mut paths = Vec::new();
        for (name, body) in [
            (
                "all.cpp",
                "//@ expect: run\n\
                 //@ std: c++20\n\
                 //@ args: -DTEST_ARG\n\
                 //@ header-unit: \"Inputs/hu.h\"\n\
                 //@ module: a=Inputs/a.cppm\n\
                 //@ module: b=Inputs/b.cppm\n\
                 //@ pch: Inputs/p.h\n\
                 //@ unit: Inputs/u.cpp\n\
                 //@ unit: Inputs/u.c\n",
            ),
            ("fail.cpp", "//@ expect: compile-fail\n//@ args: -DTEST_ARG\n"),
            ("as-hu.cpp", "//@ expect: compile-ok\n//@ as-header-unit\n//@ args: -DTEST_ARG\n"),
            ("own.cpp", "//@ expect: compile-ok\n//@ args: -DTEST_ARG -fclang-compat=19\n"),
            ("since.cpp", "//@ requires: clang>=22\n//@ args: -DTEST_ARG\n"),
            ("before.cpp", "//@ requires: clang<22\n//@ args: -DTEST_ARG\n"),
        ] {
            let p = dir.join(name);
            std::fs::write(&p, body).unwrap();
            paths.push(p);
        }
        let opts = Options {
            compiler: Some(kiln),
            toolchain: Some(crate::oracle::Oracle { version: level }),
            no_gcc: true,
            written_ref_keys_sweep: true,
            jobs: Some(1),
            paths,
            ..Options::default()
        };
        let results = execute(&opts).unwrap();
        let log = std::fs::read_to_string(&log_file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        let skipped = if level == 22 { "before.cpp" } else { "since.cpp" };
        for r in &results {
            let want = if r.name.ends_with(skipped) { Status::Skip } else { Status::Pass };
            assert_eq!(r.status, want, "{}", report(&results));
        }
        assert!(!log.contains(skipped), "{log}");
        let commands: Vec<&str> = log.lines().filter(|l| l.contains("-std=")).collect();
        for l in &commands {
            let (before_args, args) = l.split_once(" -DTEST_ARG").expect(l);
            let levels: Vec<&str> =
                before_args.split(' ').filter(|a| a.starts_with("-fclang-compat=")).collect();
            assert_eq!(levels, [format!("-fclang-compat={level}")], "{l}");
            assert_eq!(args.contains("-fclang-compat="), l.contains("own.cpp"), "{l}");
        }
        // Every kind of command was seen, once with keys on and once off.
        for source in [
            "Inputs/hu.h",
            "Inputs/a.cppm",
            "Inputs/b.cppm",
            "Inputs/p.h",
            "Inputs/u.cpp",
            "Inputs/u.c",
            "all.cpp",
            "fail.cpp",
            "as-hu.cpp",
            "own.cpp",
            if level == 22 { "since.cpp" } else { "before.cpp" },
        ] {
            let of = |keys: bool| {
                let compiles = |l: &&&str| {
                    l.split(' ').any(|a| a.ends_with(source))
                        && l.contains("-fkiln-written-ref-keys") == keys
                };
                commands.iter().filter(compiles).count()
            };
            assert_eq!((of(true), of(false)), (1, 1), "level {level}, {source}:\n{log}");
        }
        assert_eq!(commands.len(), 22, "{log}");
    }
}

/// WP-6250: the keys sweep's ceilings are level 22 counts. At another level
/// none applies and no listed test is missed, a line says so, and what must
/// be 0 still fails the run.
#[test]
fn keys_sweep_ceilings_apply_at_level_22_only() {
    use crate::written_refs::{CensusReport, PerTestCounts, SweepHeaders};

    let root = repo_root();
    let opts = Options {
        written_ref_keys_sweep: true,
        paths: vec![root.join("tests/conformance")],
        ..Options::default()
    };
    let run = |level: u32, rep: &CensusReport| {
        let mut text = String::new();
        let mut swept = PerTestCounts::new();
        let counts = rep.place_incomplete_by_reason.clone().into_iter().collect();
        swept.insert("tests/conformance/new.cpp".to_owned(), counts);
        let headers = SweepHeaders::default;
        let errs = keys_sweep_ratchet(&root, &opts, level, &[], rep, &swept, &headers, &mut text);
        (errs.join("\n"), text)
    };
    let counts = |reason: &str, n: u64| {
        let mut rep = CensusReport { files: 1, ..CensusReport::default() };
        rep.place_incomplete_by_reason.insert(reason.to_owned(), n);
        rep
    };
    let not_applied = "written-ref-keys-sweep ratchet: the ceilings are level 22 counts; not \
                       applied at level 19\n";

    let above = counts("unrecorded-selection", 1_000_000_000);
    let (errs, text) = run(19, &above);
    assert_eq!(errs, "");
    assert!(text.contains("census (files=1, level=19): "), "{text}");
    assert_eq!(text.matches(not_applied).count(), 1, "{text}");
    let (errs, text) = run(22, &above);
    assert!(errs.contains("`unrecorded-selection` rose from "), "{errs}");
    assert!(errs.contains("must sweep every test of its part"), "{errs}");
    assert!(text.contains("census (files=1, level=22): "), "{text}");
    assert!(!text.contains("not applied"), "{text}");

    let mut cycle = counts("unrecorded-selection", 1);
    cycle.nested_place[2] = 1;
    for (rep, want) in [
        (counts("unplaced", 1), "observed 1 `unplaced` key(s) (must be 0)"),
        (counts("unswept:new", 1), "unknown unswept reason `unswept:new` has count 1"),
        (cycle, "observed 1 `nested-place cycle` (must be 0)"),
        (CensusReport::default(), "no test was swept at level 19"),
    ] {
        let (errs, _) = run(19, &rep);
        assert!(errs.contains(want), "{want}: {errs}");
    }
}

/// WP-6250: outside `tests/conformance` no ceiling applies at any level, and
/// what must be 0 fails there too, as it does under it at level 19.
#[test]
fn keys_sweep_gates_apply_to_every_path_and_level() {
    use crate::written_refs::{CensusReport, PerTestCounts, SweepHeaders};

    let root = repo_root();
    let run = |path: &str, level: u32, reason: &str, n: u64| {
        let opts = Options {
            written_ref_keys_sweep: true,
            paths: vec![root.join(path)],
            ..Options::default()
        };
        let mut rep = CensusReport { files: 1, ..CensusReport::default() };
        rep.place_incomplete_by_reason.insert(reason.to_owned(), n);
        let mut text = String::new();
        let (none, headers) = (PerTestCounts::new(), SweepHeaders::default);
        let errs = keys_sweep_ratchet(&root, &opts, level, &[], &rep, &none, &headers, &mut text);
        (errs, text)
    };
    for (path, level) in [("tests/stress", 22), ("tests/stress", 19), ("tests/conformance", 19)] {
        let (errs, text) = run(path, level, "unrecorded-selection", 1_000_000_000);
        assert!(errs.is_empty(), "{path} at {level}: {errs:?}");
        assert_eq!(
            text.matches("the ceilings are level 22 counts; not applied at level 19\n").count(),
            usize::from(level == 19),
            "{path} at {level}: {text}"
        );
        for (reason, want) in [
            ("unplaced", "observed 1 `unplaced` key(s) (must be 0)"),
            ("unswept:new", "unknown unswept reason `unswept:new` has count 1"),
            ("unswept:type-head", "observed 1 `unswept:type-head` key(s) (must be 0)"),
            ("unswept:ambient", "observed 1 `unswept:ambient` key(s) (must be 0)"),
        ] {
            let (errs, _) = run(path, level, reason, 1);
            assert_eq!(errs, [format!("written-ref-keys-sweep: {want}")], "{path} at {level}");
        }
    }
    // Under `tests/conformance` at level 22 the same gate catches the two.
    for reason in ["unswept:type-head", "unswept:ambient"] {
        let (errs, _) = run("tests/conformance", 22, reason, 1);
        assert!(errs[0].contains(&format!("observed 1 `{reason}` key(s) (must be 0)")), "{errs:?}");
    }
}

/// WP-6250: a whole run prints the level it compiled at in the census line,
/// not the level of the ceilings. WP-6766: it lists its slowest tests, and a
/// run that is no sweep does not.
#[cfg(unix)]
#[test]
fn keys_sweep_run_prints_its_level() {
    let dir = std::env::temp_dir().join(format!("xtask-keys-sweep-line-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (kiln, _) = command_logging_kiln(&dir);
    let source = dir.join("t.cpp");
    std::fs::write(&source, "//@ expect: compile-ok\n").unwrap();
    let printed = [(19, true), (22, true), (22, false)].map(|(level, sweep)| {
        let opts = Options {
            compiler: Some(kiln.clone()),
            toolchain: Some(crate::oracle::Oracle { version: level }),
            no_gcc: true,
            written_ref_keys_sweep: sweep,
            jobs: Some(1),
            paths: vec![source.clone()],
            ..Options::default()
        };
        let mut text = String::new();
        let results = execute_emitting(&opts, &mut |t| text.push_str(t));
        (level, sweep, results, text)
    });
    let _ = std::fs::remove_dir_all(&dir);
    for (level, sweep, results, text) in printed {
        assert_eq!(results.unwrap()[0].status, Status::Pass, "{text}");
        let line = format!("written-ref-keys-sweep census (files=1, level={level}): ");
        assert_eq!(text.matches(&line).count(), usize::from(sweep), "{text}");
        assert_eq!(text.contains("; not applied at level 19\n"), level == 19, "{text}");
        assert_eq!(text.matches("\nslowest 1 of 1 tests (").count(), usize::from(sweep), "{text}");
        assert_eq!(text.matches("slowest ").count(), usize::from(sweep), "{text}");
    }
}

/// WP-6250: `--written-ref-keys-sweep --update` at level 19 would write its
/// counts over the level 22 ceilings: refused before anything is compiled.
#[cfg(unix)]
#[test]
fn keys_sweep_update_is_refused_at_another_level() {
    let dir = std::env::temp_dir().join(format!("xtask-keys-sweep-upd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (kiln, log) = command_logging_kiln(&dir);
    let test = dir.join("t.cpp");
    std::fs::write(&test, "//@ expect: compile-ok\n").unwrap();
    let run = |level: u32| {
        let opts = Options {
            compiler: Some(kiln.clone()),
            toolchain: Some(crate::oracle::Oracle { version: level }),
            no_gcc: true,
            written_ref_keys_sweep: true,
            update: true,
            jobs: Some(1),
            paths: vec![test.clone()],
            ..Options::default()
        };
        execute(&opts)
    };
    let refused = run(19);
    let compiled = log.exists();
    // Outside `tests/conformance`, so level 22 records nothing either.
    let accepted = run(22);
    let _ = std::fs::remove_dir_all(&dir);
    let e = refused.expect_err("level 19 must be refused");
    assert!(e.contains("records the ceilings of level 22 only (this run is at level 19"), "{e}");
    assert!(!compiled, "the refused run compiled something");
    assert_eq!(accepted.unwrap()[0].status, Status::Pass);
}

/// WP-1563: the sweep's plain `-c` that crashes is a FAIL, an ordinary
/// failure stays a SKIP; an IR test keeps its own arguments minus the
/// IR-only ones; `-flto` bitcode is recognised.
#[test]
fn debug_sweep_crash_and_args() {
    use runner::sweep_crash;
    // Fake outcomes: (exit code, timed out, stderr) -> crashed?
    assert_eq!(sweep_crash(Some(1), false, "a.cpp:3:1: error: expected ';'\n"), None);
    assert_eq!(sweep_crash(None, false, ""), Some("crashed"), "a signal");
    assert_eq!(sweep_crash(None, true, ""), Some("hung"));
    assert_eq!(sweep_crash(Some(70), false, ""), Some("crashed"), "ICE, no reproducer");
    for stderr in [
        "thread 'main' panicked at crates/kiln_sema/src/x.rs:1:1:\n",
        "kiln++: error: internal compiler error: checked mode\n",
        "LLVM ERROR: Cannot select\nPLEASE submit a bug report to ...\n",
        "kiln++: note: diagnostic msg: /tmp/a-123.cpp\n",
    ] {
        assert_eq!(sweep_crash(Some(1), false, stderr), Some("crashed"), "{stderr}");
    }
    assert!(runner::kiln_crash(Some(1), "x.rs: panicked at"));
    assert!(runner::kiln_crash(Some(70), ""));
    assert!(!runner::kiln_crash(Some(1), "LLVM ERROR: Cannot select\nPLEASE submit a bug report"));
    let spec = |src: &str| directives::parse(src, directives::Lang::Cxx).unwrap();
    let s = runner::sweep_spec(&spec(
        "//@ expect: ir\n//@ args: -fprofile-instr-generate -Xclang -disable-llvm-passes -O1\n",
    ));
    assert_eq!(s.args, strings(&["-fprofile-instr-generate", "-O1"]));
    let s = runner::sweep_spec(&spec("//@ args: -Xclang -fno-x -S -emit-llvm\n"));
    assert_eq!(s.args, strings(&["-Xclang", "-fno-x"]));
    assert!(runner::is_bitcode(b"BC\xC0\xDE\x35\x14"));
    assert!(runner::is_bitcode(&[0xDE, 0xC0, 0x17, 0x0B, 0]));
    assert!(!runner::is_bitcode(b"\x7fELF"));
}

#[test]
fn meta_header_directive_errors() {
    for bad in ["//@ meta-header: skip\n", "//@ meta-header: off\n", "//@ meta-header: skipx y\n"] {
        let src = format!("//@ expect: compile-ok\n{bad}");
        assert!(directives::parse(&src, directives::Lang::Cxx).is_err(), "{bad}");
    }
    let dup = "//@ expect: compile-ok\n//@ meta-header: skip a\n//@ meta-header: skip b\n";
    assert!(directives::parse(dup, directives::Lang::Cxx).is_err());
}

/// WP-4733: heavy standard-module detection matches `std.cppm` / `std.compat.cppm`
/// tests (compile-only, run, and implicit `import std;`) and ignores ordinary
/// module tests.
#[test]
fn is_heavy_std_module_detection() {
    assert!(runner::is_heavy_std_module_source(
        "//@ expect: compile-fail\n//@ std: c++20\n//@ module: std=%{libcxx_modules}/std.cppm\nimport std;\n"
    ));
    assert!(runner::is_heavy_std_module_source(
        "//@ expect: run\n//@ std: c++23\n//@ module: std=%{libcxx_modules}/std.cppm\nimport std;\n"
    ));
    assert!(runner::is_heavy_std_module_source(
        "//@ expect: run\n//@ std: c++20\n//@ module: std.compat=%{libcxx_modules}/std.compat.cppm\nimport std.compat;\n"
    ));
    assert!(runner::is_heavy_std_module_source(
        "//@ expect: run\n//@ std: c++20\n//@ args: -stdlib=libc++\nimport std;\n"
    ));
    assert!(runner::is_heavy_std_module_source(
        "//@ expect: compile-ok\nexport import std.compat;\n"
    ));

    // Ordinary module tests and non-std files must not be serialized.
    assert!(!runner::is_heavy_std_module_source(
        "//@ expect: compile-ok\n//@ module: a=Inputs/a.cppm\nimport a;\n"
    ));
    assert!(!runner::is_heavy_std_module_source(
        "//@ expect: compile-ok\n//@ module: std=Inputs/tiny.cppm\nimport std;\n"
    ));
    assert!(!runner::is_heavy_std_module_source(
        "//@ expect: compile-ok\n// import std;\nint main() { return 0; }\n"
    ));

    let root = repo_root();
    for rel in [
        "tests/conformance/module.import/import-std-compat.cpp",
        "tests/conformance/module.import/import-std-format.cpp",
        "tests/conformance/module.import/import-std-hidden.cpp",
        "tests/conformance/module.import/import-std-ranges.cpp",
        "tests/conformance/module.import/import-std-two-step.cpp",
        "tests/conformance/module.import/import-std-vector.cpp",
    ] {
        assert!(runner::is_heavy_std_module_test(&root.join(rel)), "expected heavy: {rel}");
    }
    assert!(
        !runner::is_heavy_std_module_test(
            &root.join("tests/conformance/module.import/import-order.cpp")
        ),
        "ordinary module test must not be heavy"
    );
    assert!(!runner::is_heavy_std_module_test(&root.join("tests/does-not-exist.cpp")));
}

/// WP-4733: `WorkQueue` runs normal tests concurrently across the worker pool
/// first, then runs heavy tests exclusively one at a time (`max_heavy == 1`,
/// zero overlap with normal tests).
#[test]
fn work_queue_runs_heavy_exclusively_after_normal() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let heavy_indices = [1_usize, 4, 7, 10];
    let total = 12_usize;
    let normal_count = total - heavy_indices.len();
    let queue = runner::WorkQueue::new(total, |i| heavy_indices.contains(&i));

    let active_normal = AtomicUsize::new(0);
    let max_normal = AtomicUsize::new(0);
    let active_heavy = AtomicUsize::new(0);
    let max_heavy = AtomicUsize::new(0);
    let overlap_violations = AtomicUsize::new(0);
    let normal_done = AtomicUsize::new(0);
    let ran = Mutex::new(vec![0_usize; total]);

    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(item) = queue.next() {
                    let idx = item.index();
                    if item.is_heavy() {
                        if active_normal.load(Ordering::SeqCst) != 0
                            || normal_done.load(Ordering::SeqCst) != normal_count
                        {
                            overlap_violations.fetch_add(1, Ordering::SeqCst);
                        }
                        let now = active_heavy.fetch_add(1, Ordering::SeqCst) + 1;
                        max_heavy.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(8));
                        active_heavy.fetch_sub(1, Ordering::SeqCst);
                    } else {
                        if active_heavy.load(Ordering::SeqCst) != 0 {
                            overlap_violations.fetch_add(1, Ordering::SeqCst);
                        }
                        let now = active_normal.fetch_add(1, Ordering::SeqCst) + 1;
                        max_normal.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(8));
                        active_normal.fetch_sub(1, Ordering::SeqCst);
                        normal_done.fetch_add(1, Ordering::SeqCst);
                    }
                    ran.lock().unwrap()[idx] += 1;
                }
            });
        }
    });

    assert_eq!(overlap_violations.load(Ordering::SeqCst), 0, "heavy overlapped with normal");
    assert_eq!(max_heavy.load(Ordering::SeqCst), 1, "two heavy tests overlapped");
    assert!(max_normal.load(Ordering::SeqCst) >= 2, "normal tests must still run in parallel");
    assert_eq!(active_heavy.load(Ordering::SeqCst), 0);
    assert_eq!(active_normal.load(Ordering::SeqCst), 0);
    assert_eq!(*ran.lock().unwrap(), vec![1; total], "every test must run exactly once");
}

/// WP-4733: a panic inside a normal or heavy test drops `SlotGuard` so
/// remaining normal and heavy tests still execute without deadlocking.
#[test]
fn work_queue_releases_slots_on_panic() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let queue = runner::WorkQueue::new(6, |i| i < 3);
    let active_heavy = AtomicUsize::new(0);
    let max_heavy = AtomicUsize::new(0);
    let completed = Mutex::new(Vec::new());

    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(item) = queue.next() {
                    let idx = item.index();
                    let is_heavy = item.is_heavy();
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let _held = item;
                        if is_heavy {
                            let now = active_heavy.fetch_add(1, Ordering::SeqCst) + 1;
                            max_heavy.fetch_max(now, Ordering::SeqCst);
                            if idx == 0 {
                                active_heavy.fetch_sub(1, Ordering::SeqCst);
                                panic!("simulated panic in heavy test");
                            }
                            std::thread::sleep(Duration::from_millis(5));
                            active_heavy.fetch_sub(1, Ordering::SeqCst);
                        } else if idx == 3 {
                            panic!("simulated panic in normal test");
                        }
                        idx
                    }));
                    if let Ok(done_idx) = res {
                        completed.lock().unwrap().push(done_idx);
                    }
                }
            });
        }
    });

    let mut done = completed.into_inner().unwrap();
    done.sort_unstable();
    assert_eq!(
        done,
        vec![1, 2, 4, 5],
        "all non-panicking tests must finish after normal and heavy panics"
    );
    assert_eq!(max_heavy.load(Ordering::SeqCst), 1, "heavy serialization must hold after panic");
}

/// Every compile of the suite checks the lexical lists (WP-5596).
#[test]
fn every_compile_checks_the_lexical_lists() {
    let mut cmd = Command::new("kiln++");
    runner::set_kiln_env(&mut cmd, "llvm".as_ref());
    let env = |k: &str| cmd.get_envs().find(|e| e.0 == k).and_then(|e| e.1);
    assert_eq!(env("KILN_VERIFY_LEXICAL_LISTS"), Some("1".as_ref()));
    assert_eq!(env("KILN_LLVM_DIR"), Some("llvm".as_ref()));
}
