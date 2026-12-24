use super::*;

fn row(program: &str, instructions: u64, peak: u64) -> (String, Figures) {
    (program.to_owned(), Figures { instructions, peak })
}

fn baseline() -> Baseline {
    Baseline {
        setup: vec![("valgrind".into(), "valgrind-3.24.0".into())],
        programs: vec![row("soa", 1_000_000, 1000), row("fib", 2_000_000, 0)],
        history: vec!["2026-12-23 first record".into()],
    }
}

/// One failure per call, holding every text of `parts`.
fn fails(measured: &[(String, Figures)], parts: &[&str]) {
    let f = compare(&baseline(), measured);
    assert_eq!(f.len(), 1, "{f:?}");
    for p in parts {
        assert!(f[0].contains(p), "no `{p}` in {f:?}");
    }
}

#[test]
fn the_baseline_file_round_trips() {
    let b = baseline();
    assert_eq!(Baseline::parse(&b.render()).unwrap(), b);
    for bad in ["program soa: instructions x peak-bytes 1", "program soa: 1 2", "nonsense", "a: b"]
    {
        assert!(Baseline::parse(bad).unwrap_err().starts_with("line 1: "), "{bad}");
    }
}

/// 1 % both ways passes; 1.1 % slower, 1.1 % faster, a missing row and a row
/// too many each fail with a text of their own.
#[test]
fn each_failure_has_its_own_text() {
    let fib = || row("fib", 2_000_000, 0);
    assert_eq!(compare(&baseline(), &baseline().programs), [""; 0]);
    assert_eq!(compare(&baseline(), &[row("soa", 1_010_000, 1010), fib()]), [""; 0]);
    assert_eq!(compare(&baseline(), &[row("soa", 990_000, 990), fib()]), [""; 0]);
    fails(
        &[row("soa", 1_011_000, 1000), fib()],
        &["soa: 1011000 instructions is +1.10 %", "got more expensive"],
    );
    fails(
        &[row("soa", 989_000, 1000), fib()],
        &["soa: 989000 instructions is -1.10 %", "Lower the baseline in this PR"],
    );
    fails(
        &[row("soa", 1_000_000, 1011), fib()],
        &["soa: 1011 bytes of Oven peak memory", "got more expensive"],
    );
    fails(&[row("soa", 1_000_000, 1000), row("fib", 2_000_000, 8)], &["fib: 8 bytes", "+100.00 %"]);
    fails(
        &[row("soa", 1_000_000, 1000), fib(), row("new", 1, 1)],
        &["new: the baseline has no row for this program"],
    );
    fails(&[row("soa", 1_000_000, 1000)], &["fib: the baseline has a row for a program"]);
}

/// The table shows figure, ceiling and margin, and marks the program that
/// does not count as a guard.
#[test]
fn the_table_marks_what_does_not_carry_the_gate() {
    let t = table(&baseline(), &[row("soa", 1_000_000, 1000), row("builtins-strlen", 5, 5)]);
    let lines: Vec<&str> = t.lines().collect();
    assert!(lines[1].starts_with("soa ") && lines[1].contains(" 1010000 "), "{t}");
    assert!(lines[1].contains("0.99%") && !lines[1].contains("carry"), "{t}");
    assert!(lines[2].ends_with("(does not carry the gate)"), "{t}");
    assert!(NOT_A_GUARD.iter().all(|p| PROGRAMS.contains(p)));
}

#[test]
fn a_binary_of_another_profile_is_refused() {
    let dir = scratch("profile");
    let kiln = dir.join("kiln++");
    let check = |text: &str| {
        std::fs::write(&kiln, text).unwrap();
        check_profile(&kiln)
    };
    assert_eq!(check("\0\x7fkiln-build-profile=release;\0"), Ok(()));
    let e = check("\0kiln-build-profile=debug;\0").unwrap_err();
    assert!(e.contains("was built with the `debug` profile"), "{e}");
    let e = check("no marker").unwrap_err();
    assert!(e.contains("does not say which profile"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn figures_are_read_from_the_two_reports() {
    let text = "constexpr: memory allocs=1 bytes=40 peak-live=40 reclaimed=40 peak-arena=48\n\
                ==7== Collected : 269037910\n";
    assert_eq!(parse_figures(text), Some(Figures { instructions: 269_037_910, peak: 48 }));
    assert_eq!(parse_figures("==7== Collected : 5\n"), None);
    assert_eq!(program_args("//@ args: -a -b=1\nint x;\n"), ["-a", "-b=1"]);
    assert_eq!(cpu("processor : 0\nmodel name\t: Some CPU\n"), "Some CPU");
    assert_eq!(cpu("CPU implementer\t: 0x41\nCPU part\t: 0xd4f\n"), "0x41 0xd4f");
}

/// The build is keyed on the compiler's sources, not on tests, docs or
/// xtask.
#[test]
fn only_the_compilers_sources_are_in_the_key() {
    for yes in ["crates/kiln_oven/src/vm.rs", "crates/kiln_driver/build.rs", "Cargo.lock"] {
        assert!(is_build_input(yes), "{yes}");
    }
    for no in ["crates/kiln_driver/tests/x.rs", "xtask/src/main.rs", "docs/VALIDATION.md"] {
        assert!(!is_build_input(no), "{no}");
    }
}

#[test]
fn bless_wants_a_reason_and_no_ci() {
    let with = |r: &str| Options { bless: Some(r.to_owned()), kiln: None };
    assert_eq!(with("faster calls").check(false), Ok(()));
    assert!(with("faster calls").check(true).unwrap_err().contains("does not run in CI"));
    assert!(with("").check(false).unwrap_err().contains("needs a reason"));
    assert!(with("a\nhistory: b").check(false).unwrap_err().contains("needs a reason"));
    assert_eq!(Options::default().check(true), Ok(()));
}

/// The recorded files parse, and hold exactly the programs the step runs.
#[test]
fn the_recorded_baselines_name_the_programs() {
    let dir = util::repo_root().join("bench/baselines");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.starts_with("oven-guard-") {
            continue;
        }
        n += 1;
        let b = Baseline::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let rows: Vec<&str> = b.programs.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(rows, PROGRAMS, "{name}");
        assert_eq!(b.setup("profile"), Some(PROFILE.label()), "{name}");
        assert!(!b.history.is_empty(), "{name}");
    }
    assert!(n > 0, "no baseline in {}", dir.display());
    for p in PROGRAMS {
        let source =
            std::fs::read_to_string(util::repo_root().join(format!("bench/oven/{p}.cpp"))).unwrap();
        assert!(!source.contains("#include"), "{p} includes a header");
    }
}

/// The step end to end with a stand-in for valgrind: missing valgrind, a
/// missing baseline, `--bless`, then a pass, a loss and a changed tool.
#[cfg(unix)]
#[test]
fn the_step_end_to_end() {
    let root = util::repo_root();
    let dir = scratch("e2e");
    let kiln = dir.join("kiln++");
    std::fs::write(&kiln, "kiln-build-profile=release;").unwrap();
    let valgrind = dir.join("valgrind");
    let install = |version: &str, count: u64| {
        let text = format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo {version}; exit 0; fi\n\
             echo 'constexpr: memory allocs=0 bytes=8 peak-live=8 reclaimed=0 peak-arena=8' >&2\n\
             echo '==1== Collected : {count}' >&2\n"
        );
        std::fs::write(&valgrind, text).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&valgrind, mode).unwrap();
    };
    let file = dir.join("baseline.txt");
    let opts = Options { kiln: Some(kiln), bless: None };
    let step = |o: &Options| run_with(o, &root, &file, &valgrind);

    let e = step(&opts).unwrap_err();
    assert!(e.contains("needs valgrind and did not run"), "{e}");
    install("valgrind-1", 100_000);
    assert_eq!(step(&opts), Ok(()), "no ceilings for this architecture is a loud pass");
    assert!(!file.exists());
    let bless = Options { bless: Some("first record".into()), ..opts.clone() };
    assert_eq!(step(&bless), Ok(()));
    assert_eq!(step(&opts), Ok(()));
    install("valgrind-2", 101_100);
    let e = step(&opts).unwrap_err();
    assert!(e.starts_with("8 of the figures failed") && e.contains("+1.10 %"), "{e}");
    assert!(e.ends_with(&format!("do not record, see {DRIFT}")), "{e}");
    let doc = std::fs::read_to_string(root.join("docs/VALIDATION.md")).unwrap();
    assert!(doc.contains("\n#### Drift from earlier changes\n"), "{DRIFT} is gone");
    let again = Options { bless: Some("slower on purpose".into()), ..opts.clone() };
    assert_eq!(step(&again), Ok(()));
    assert_eq!(step(&opts), Ok(()));
    let b = Baseline::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(b.history.len(), 2);
    assert!(b.history[0].ends_with(" first record"), "{:?}", b.history);
    assert!(b.history[1].ends_with(" slower on purpose"), "{:?}", b.history);
    let now = [("valgrind".to_owned(), "valgrind-3".to_owned())];
    let lines = setup_lines(&now, &b);
    assert!(lines.contains("valgrind-3   <- CHANGED, recorded with: valgrind-2"), "{lines}");
    std::fs::remove_dir_all(&dir).unwrap();
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("xtask-oven-guard-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
