//! The sweep's judgement of one job, with shell scripts as the compilers
//! (WP-6510).
use super::*;

/// Writes the statistics line and the object of a compile that passed; the
/// object's text is `$object`, which every script sets to `same` first.
const PASS: &str = r#"
echo '{"backend":"hod","in_process":true}' >> "$KILN_STATS_LOG"
printf '%s' "$object" > out.o
"#;

/// The first start waits past any time limit, later ones go on.
const WAIT_ONCE: &str = r#"mkdir "$0.started" 2>/dev/null && exec sleep 60
"#;

struct Stubs {
    dir: PathBuf,
}

impl Stubs {
    /// A child process makes the scripts, so that no thread that forks holds
    /// one open for writing (`ETXTBSY`).
    fn new(tag: &str, stock: &str, wrapper: &str) -> Stubs {
        let dir = std::env::temp_dir().join(format!("kiln-sweep-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scratch")).unwrap();
        for (name, body) in [("stock", stock), ("wrapper", wrapper)] {
            let side = dir.join(format!("{name}.txt"));
            std::fs::write(&side, format!("#!/bin/sh\nobject=same\n{body}")).unwrap();
            let made = Command::new("sh")
                .args(["-c", "cp \"$1\" \"$2\" && chmod 755 \"$2\"", "sh"])
                .args([&side, &dir.join(name)])
                .status()
                .unwrap();
            assert!(made.success());
        }
        Stubs { dir }
    }

    fn verdict(&self) -> Verdict {
        self.run(Mode::Dual, false).0
    }

    /// One job's result and the lines printed meanwhile.
    fn run(&self, mode: Mode, github: bool) -> (Verdict, Vec<String>) {
        let lines = Mutex::new(Vec::new());
        let out = |line: &str| lines.lock().unwrap().push(line.to_owned());
        let file = File { path: "a.cpp".into(), lang: Lang::Cxx, args: Vec::new() };
        let llvm = PathBuf::from("/usr/lib/llvm-22");
        let tools = Tools {
            mode,
            mem_limit: None,
            stock: &self.dir.join("stock"),
            wrapper: &self.dir.join("wrapper"),
            hod: Path::new("hod"),
            scratch: &self.dir.join("scratch"),
            time_limit: Duration::from_secs(3),
            slow: Duration::from_secs(2),
            print: &Printer { github, out: &out },
        };
        let v = Job { file: &file, llvm: &llvm, g: false }.run(&tools, 0);
        (v, lines.into_inner().unwrap())
    }
}

impl Drop for Stubs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn equal_objects_pass() {
    let v = Stubs::new("equal", PASS, PASS).verdict();
    assert_eq!((v.kind, v.bad), ("taken in process, same bytes", false));
    assert_eq!((v.cause.as_str(), v.tries.again.len()), ("", 0));
}

#[test]
fn a_row_that_differs_says_how_each_compile_ended() {
    let other = format!("object=other\n{PASS}");
    let v = Stubs::new("bytes", PASS, &other).verdict();
    assert_eq!((v.kind, v.bad), ("DIFF: object bytes", true));
    assert!(v.cause.starts_with("external: exit code 0 after "), "{}", v.cause);
    assert!(v.cause.contains("; in process: exit code 0 after "), "{}", v.cause);
}

/// A crash and an exit status stand after one start, with the status or
/// signal and the end of stderr in the row: the second start would pass.
#[test]
fn a_failed_wrapper_is_not_started_again() {
    let ends = [
        ("signal", "kill -SEGV $$", "killed by signal 11 after "),
        ("exit", "exit 3", "exit code 3 after "),
    ];
    for (tag, end, said) in ends {
        let once = format!(
            "if mkdir \"$0.started\" 2>/dev/null; then echo one >&2; echo two >&2; {end}; fi\n{PASS}"
        );
        let v = Stubs::new(tag, PASS, &once).verdict();
        assert_eq!((v.kind, v.bad), ("DIFF: the wrapper failed", true));
        assert_eq!(v.tries.again.len(), 0);
        let (_, wrapper) = v.cause.split_once("; in process: ").unwrap();
        assert!(wrapper.starts_with(said), "{}", v.cause);
        assert!(wrapper.ends_with("s, stderr: one | two"), "{}", v.cause);
    }
}

#[test]
fn a_held_up_compile_is_started_once_more() {
    let once = format!("{WAIT_ONCE}{PASS}");
    for (tag, stock, wrapper) in [("wait-in", PASS, &*once), ("wait-ext", &*once, PASS)] {
        let v = Stubs::new(tag, stock, wrapper).verdict();
        assert_eq!((v.kind, v.bad), ("taken in process, same bytes", false), "{tag}");
        let [again] = &v.tries.again[..] else { panic!("{tag}: {:?}", v.tries) };
        assert!(again.contains(": timed out after 3."), "{again}");
        assert!(again.contains("; once more: exit code 0 after "), "{again}");
        assert!(v.tries.longest >= Duration::from_secs(3));
        #[cfg(target_os = "linux")]
        assert!(again.contains("at the limit: sleep cpu 0.0s"), "{again}");
    }
}

/// The second start is compared like any other: a difference stays one.
#[test]
fn a_difference_after_a_hold_up_fails() {
    let once = format!("{WAIT_ONCE}object=other\n{PASS}");
    let v = Stubs::new("wait-bytes", PASS, &once).verdict();
    assert_eq!((v.kind, v.bad, v.tries.again.len()), ("DIFF: object bytes", true, 1));
}

#[test]
fn a_compile_held_up_twice_fails_on_either_route() {
    for (tag, stock, wrapper, kind) in [
        ("twice-in", PASS, "exec sleep 60", "LIMIT: the wrapper was held up twice"),
        ("twice-ext", "exec sleep 60", PASS, "LIMIT: the stock compile was held up twice"),
    ] {
        let v = Stubs::new(tag, stock, wrapper).verdict();
        assert_eq!((v.kind, v.bad, v.tries.again.len()), (kind, true, 1));
        assert!(v.cause.contains("timed out after 3."), "{}", v.cause);
    }
}

fn ran(how: How) -> Ran {
    let stats = Stats { backend: "hod".into(), in_process: true, ..Stats::default() };
    let ended = Ended { how, text: String::new(), elapsed: Duration::ZERO };
    Ran { ended, stats: Some(stats), object: Some(vec![1]) }
}

/// Only a job whose stock compile answered "no object" passes uncompared.
#[test]
fn every_end_has_its_kind() {
    let stock = |how| judge(&ran(how), None);
    assert_eq!(stock(How::Failed), ("compile failed (stock)", None, false));
    assert_eq!(stock(How::OutOfMemory), ("compile failed (stock, memory cap)", None, false));
    assert_eq!(stock(How::RanAway), ("LIMIT: the stock compile ran away", None, true));
    let wrapper = |how| judge(&ran(How::Passed), Some(&ran(how)));
    assert_eq!(wrapper(How::Passed), ("taken in process, same bytes", None, false));
    assert_eq!(wrapper(How::OutOfMemory), ("DIFF: the wrapper failed (memory cap)", None, true));
    assert_eq!(wrapper(How::RanAway), ("DIFF: the wrapper ran away", None, true));
}

/// A compile that ran away or hit the memory cap once stands: the second
/// start would pass.
#[cfg(target_os = "linux")]
#[test]
fn only_a_held_up_compile_is_started_again() {
    let once = |end: &str| format!("if mkdir \"$0.started\" 2>/dev/null; then {end}; fi\n{PASS}");
    let spin = once("while :; do :; done");
    let oom = once("echo 'memory allocation of 1 bytes failed' >&2; kill -ABRT $$");
    for (tag, wrapper, kind) in [
        ("spin", spin, "DIFF: the wrapper ran away"),
        ("oom", oom, "DIFF: the wrapper failed (memory cap)"),
    ] {
        let v = Stubs::new(tag, PASS, &wrapper).verdict();
        assert_eq!((v.kind, v.bad, v.tries.again.len()), (kind, true, 0), "{tag}: {}", v.cause);
    }
}

/// A wrapper that logs `first` and is then held up, and that logs `second`
/// and passes when it is started again.
fn logs_then_waits(first: &str, second: &str) -> String {
    let log = |line: &str| format!("echo '{line}' >> \"$KILN_HOD_BRIDGE_LOG\"");
    format!(
        "if mkdir \"$0.started\" 2>/dev/null; then {}; exec sleep 60; fi\n{}\n{PASS}",
        log(first),
        log(second)
    )
}

/// `bridge-eq` starts a held-up compile once more, and the first start's
/// log does not count.
#[test]
fn bridge_eq_starts_a_held_up_compile_once_more() {
    let equal = r#"{"route":"bridge","eq":"equal"}"#;
    let stubs = Stubs::new("eq-wait", PASS, &logs_then_waits(equal, equal));
    let (v, lines) = stubs.run(Mode::BridgeEq, false);
    assert_eq!((v.kind, v.bad, v.tries.again.len()), ("equal", false, 1));
    assert_eq!(v.route.as_deref(), Some("equal"));
    let starts: Vec<_> = lines.iter().filter_map(|l| l.split_whitespace().next()).collect();
    assert_eq!(starts, ["SLOW", "LIMIT"], "{lines:#?}");
}

/// A difference logged before the hold-up is the result: a second start
/// that finds none would hide it.
#[test]
fn a_difference_logged_before_a_hold_up_stands() {
    let equal = r#"{"route":"bridge","eq":"equal","dual":"equal"}"#;
    for (tag, mode, first, kind) in [
        ("eq-diff", Mode::BridgeEq, r#"{"route":"bridge","eq":"different:f"}"#, "DIFF"),
        (
            "dual-diff",
            Mode::Dual,
            r#"{"route":"bridge","dual":".text"}"#,
            "DIFF: the wrapper failed",
        ),
    ] {
        let (v, lines) = Stubs::new(tag, PASS, &logs_then_waits(first, equal)).run(mode, false);
        assert_eq!((v.kind, v.bad, v.tries.again.len()), (kind, true, 0), "{tag}");
        let limits: Vec<_> = lines.iter().filter(|l| l.starts_with("LIMIT ")).collect();
        let [limit] = limits[..] else { panic!("{tag}: {lines:#?}") };
        assert!(
            limit.ends_with("; not started again: its bridge log holds a difference"),
            "{limit}"
        );
    }
}

#[test]
fn only_a_logged_difference_stops_the_second_start() {
    let log = std::env::temp_dir().join(format!("kiln-sweep-log-{}", std::process::id()));
    let holds = |text: &str| {
        std::fs::write(&log, text).unwrap();
        holds_difference(&log)
    };
    for eq in ["equal", "debug", "refused:x", "fallback:y"] {
        assert!(!holds(&format!("{{\"eq\":\"{eq}\",\"dual\":\"equal\"}}\n")), "{eq}");
    }
    assert!(!holds("") && !holds("{\"eq\":\"diff"));
    assert!(holds("{\"eq\":\"equal\"}\n{\"eq\":\"different:f\"}\n{\"eq\":\"eq"));
    assert!(holds("{\"dual\":\"equal\"}\n{\"dual\":\".text\"}\n"));
    std::fs::remove_file(&log).unwrap();
    assert!(!holds_difference(&log));
}

/// The second start's statistics count, not what the first one left.
#[test]
fn a_second_start_without_statistics_fails() {
    let wrapper = "if mkdir \"$0.started\" 2>/dev/null; then\n\
        echo '{\"backend\":\"hod\",\"in_process\":true}' >> \"$KILN_STATS_LOG\"\n\
        exec sleep 60; fi\nprintf same > out.o\n";
    let v = Stubs::new("no-stats", PASS, wrapper).verdict();
    assert_eq!((v.kind, v.bad, v.tries.again.len()), ("DIFF: the wrapper failed", true, 1));
}

/// One `SLOW` line for a start that takes long, however often it is looked
/// at, and the `LIMIT` line; in a GitHub job that one is also a warning.
#[test]
fn a_held_up_compile_is_named_once_and_annotated() {
    let once = format!("{WAIT_ONCE}{PASS}");
    for github in [false, true] {
        let tag = format!("lines-{github}");
        let (v, lines) = Stubs::new(&tag, PASS, &once).run(Mode::Dual, github);
        assert!(!v.bad);
        assert!(lines[0].starts_with("SLOW a.cpp \t/usr/lib/llvm-22\t0\tin process: after "));
        let limit = format!("LIMIT a.cpp \t/usr/lib/llvm-22\t0\t{}", v.tries.again[0]);
        assert_eq!(lines[1], limit);
        let text = limit.replace('%', "%25");
        let warning = format!("::warning title=Sweep compile over the time limit::{text}");
        assert_eq!(lines[2..], if github { vec![warning] } else { vec![] });
    }
}

/// The summary: each failing row with its word and its cause, the compiles
/// started twice, and the two kinds of failure counted apart.
#[test]
fn the_summary_names_and_counts_what_fails() {
    let file = File { path: "a.cpp".into(), lang: Lang::Cxx, args: Vec::new() };
    let llvm = PathBuf::from("L");
    let job = |g| Job { file: &file, llvm: &llvm, g };
    let verdict = |kind, cause: &str, again: usize| Verdict {
        kind,
        route: None,
        reason: None,
        external: "hod".into(),
        in_process: "-".into(),
        bad: !cause.is_empty(),
        cause: cause.into(),
        tries: Tries { again: vec![String::new(); again], longest: Duration::ZERO },
    };
    let results = [
        (0, verdict("DIFF: the wrapper failed", "exit code 3", 0)),
        (1, verdict("LIMIT: the wrapper was held up twice", "100% \nwaiting", 1)),
        (2, verdict("taken in process, same bytes", "", 1)),
    ];
    let sweep = Sweep::parse(["--llvm-dir", "L", "x"].map(String::from).into_iter(), Mode::Dual);
    let sweep = sweep.unwrap();
    let summary = |results: &[(usize, Verdict)], github| {
        let lines = Mutex::new(Vec::new());
        let out = |line: &str| lines.lock().unwrap().push(line.to_owned());
        let jobs = [job(false), job(true), job(false)];
        let end = sweep.summarize(&Printer { github, out: &out }, &jobs, results);
        (end, lines.into_inner().unwrap())
    };
    let (end, lines) = summary(&results, false);
    assert_eq!(end.unwrap_err(), "1 differences, 1 compiles over the time limit");
    assert!(lines.contains(&"  started twice (held up over the time limit): 2".to_owned()));
    let diff = "DIFF a.cpp \tL\t0\thod\t-\tDIFF: the wrapper failed\texit code 3";
    let limit = "LIMIT a.cpp \tL\t1\thod\t-\tLIMIT: the wrapper was held up twice\t100% \nwaiting";
    assert_eq!(lines[lines.len() - 2..], [diff, limit]);
    let (_, lines) = summary(&results, true);
    let warning = "::warning title=Sweep compile over the time limit::LIMIT a.cpp \tL\t1\thod\t-\t\
        LIMIT: the wrapper was held up twice\t100%25 %0Awaiting";
    assert_eq!(lines[lines.len() - 3..], [diff, limit, warning]);
    assert_eq!(summary(&results[..1], false).0.unwrap_err(), "1 differences");
    assert_eq!(summary(&results[2..], false).0, Ok(()));
}
