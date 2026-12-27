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
        let file = File { path: "a.cpp".into(), lang: Lang::Cxx, args: Vec::new() };
        let llvm = PathBuf::from("/usr/lib/llvm-22");
        let tools = Tools {
            mode: Mode::Dual,
            mem_limit: None,
            stock: &self.dir.join("stock"),
            wrapper: &self.dir.join("wrapper"),
            hod: Path::new("hod"),
            scratch: &self.dir.join("scratch"),
            time_limit: Duration::from_secs(3),
            slow: Duration::from_secs(2),
        };
        Job { file: &file, llvm: &llvm, g: false }.run(&tools, 0)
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
