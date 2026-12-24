//! The jobserver client over a terminal device (`spec/harness.md`
//! "Jobserver"; WP-5979). A pseudo-terminal pair needs `ioctl`s, which
//! xtask cannot call (`forbid(unsafe_code)`), so a helper process
//! (`xtask/fixtures/terminal-job-server.py`) holds the server's side. Its
//! tokens are distinct bytes: a byte that no client had read, one written
//! twice, and one kept all change what [`Server::settle`] answers.

use super::{Channel, Client, Kind, jobserver_cmd, not_raw, refill};
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The helper process and the path it hands out.
pub(super) struct Server {
    child: Child,
    ask: Option<ChildStdin>,
    answers: BufReader<ChildStdout>,
    pub(super) path: PathBuf,
}

impl Server {
    /// `None` (with a line on stderr) without python3.
    pub(super) fn start(tokens: usize, options: &[&str]) -> Option<Self> {
        if !Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success()) {
            eprintln!("python3 not installed; skipping the terminal job server test");
            return None;
        }
        let script = crate::util::repo_root().join("xtask/fixtures/terminal-job-server.py");
        let mut child = Command::new("python3")
            .arg(script)
            .arg(tokens.to_string())
            .args(options)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let ask = child.stdin.take();
        let answers = BufReader::new(child.stdout.take().unwrap());
        let mut s = Self { child, ask, answers, path: PathBuf::new() };
        s.path = PathBuf::from(s.answer());
        assert!(s.path.is_absolute(), "the helper printed {}", s.path.display());
        Some(s)
    }

    fn answer(&mut self) -> String {
        let mut line = String::new();
        self.answers.read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    }

    fn tell(&mut self, line: &str) -> String {
        writeln!(self.ask.as_mut().unwrap(), "{line}").unwrap();
        self.answer()
    }

    /// The idle tokens, sorted, once there are at least `n` of them (or
    /// after 30 s), and how many bytes clients ever wrote back.
    pub(super) fn settle(&mut self, n: usize) -> (String, usize) {
        let line = self.tell(&format!("settle {n}"));
        let (tokens, back) = line.rsplit_once(' ').unwrap();
        (tokens.to_owned(), back.parse().unwrap())
    }

    pub(super) fn give(&mut self, token: &str) {
        assert_eq!(self.tell(&format!("give {token}")), "given");
    }

    fn hang_up(&mut self) {
        assert_eq!(self.tell("hangup"), "closed");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.ask.take());
        let _ = self.child.wait();
    }
}

fn refused(path: &Path) -> String {
    Client::open(path).unwrap_err().to_string()
}

#[test]
fn bounds_concurrency_by_pool_plus_implicit() {
    let Some(mut server) = Server::start(2, &[]) else { return };
    let c = Client::open(&server.path).unwrap();
    assert_eq!(c.describe(), Some(format!("terminal:{}", server.path.display())));
    let (live, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                for _ in 0..5 {
                    let _t = c.acquire();
                    let n = live.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(n, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(5));
                    live.fetch_sub(1, Ordering::SeqCst);
                }
            });
        }
    });
    let peak = peak.load(Ordering::SeqCst);
    assert!(peak <= 3, "peak {peak} exceeds 2 pool tokens + the implicit one");
    assert!(peak >= 2, "peak {peak}: the pool was never used");
    let (tokens, back) = server.settle(2);
    assert_eq!(tokens, "ab");
    assert!(back >= 1, "nothing came back to the server");
}

#[test]
fn implicit_token_frees_a_waiter() {
    let Some(mut server) = Server::start(0, &[]) else { return };
    let c = Client::open(&server.path).unwrap();
    let first = c.acquire();
    assert_eq!(first.kind, Kind::Implicit);
    std::thread::scope(|s| {
        let h = s.spawn(|| c.acquire().kind);
        std::thread::sleep(Duration::from_millis(50));
        drop(first);
        assert_eq!(h.join().unwrap(), Kind::Implicit);
    });
    assert_eq!(server.settle(0), (String::new(), 0), "a byte nobody had read");
}

#[test]
fn release_all_returns_held_and_spare_bytes() {
    let Some(mut server) = Server::start(3, &[]) else { return };
    let c = Client::open(&server.path).unwrap();
    let _implicit = c.acquire();
    let (a, b) = (c.acquire(), c.acquire());
    assert_eq!((a.kind, b.kind), (Kind::Pool(b'a'), Kind::Pool(b'b')));
    assert_eq!(server.settle(1), ("c".into(), 0));
    assert_eq!(c.release_all(), 2);
    assert_eq!(c.release_all(), 0, "idempotent");
    drop((a, b));
    assert_eq!(c.acquire().kind, Kind::Free);
    assert_eq!(server.settle(3), ("abc".into(), 2));
}

#[test]
fn tokens_return_on_panic() {
    let Some(mut server) = Server::start(1, &[]) else { return };
    let c = Client::open(&server.path).unwrap();
    let _implicit = c.acquire();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let t = c.acquire();
        assert_eq!(t.kind, Kind::Pool(b'a'));
        panic!("worker died");
    }));
    assert!(r.is_err());
    assert_eq!(server.settle(1), ("a".into(), 1));
}

/// Other processes of the same run block in `read` on the terminal, and
/// tokens keep coming, one at a time. A waiting worker gets its turn among
/// them: about one token in four. A helper that only looked now and then would
/// get about none, because a sleeping reader keeps every look out.
#[test]
fn a_waiter_is_not_starved_by_blocked_readers() {
    const READERS: usize = 3;
    const TOKENS: usize = 60;
    let Some(mut server) = Server::start(0, &[]) else { return };
    // Not `Client`s: each takes what it gets and never gives it back.
    let mut readers: Vec<Child> = (0..READERS)
        .map(|_| {
            let terminal = super::open_terminal(&server.path).unwrap();
            Command::new("cat").stdin(terminal).stdout(Stdio::null()).spawn().unwrap()
        })
        .collect();
    let start = Instant::now();
    let reads = |pid: u32| {
        let call = std::fs::read_to_string(format!("/proc/{pid}/syscall")).unwrap_or_default();
        call.split_whitespace().nth(1) == Some("0x0") // its stdin
    };
    while !readers.iter().all(|r| reads(r.id())) {
        assert!(start.elapsed() < Duration::from_secs(60), "`cat` does not read");
        std::thread::sleep(Duration::from_millis(1));
    }
    let c = Client::open(&server.path).unwrap();
    let implicit = c.acquire();
    let (kind, given) = std::thread::scope(|s| {
        let worker = s.spawn(|| c.acquire().kind);
        while !c.pool.as_ref().unwrap().lock().reading {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(50));
        let mut given = 0;
        while given < TOKENS && !worker.is_finished() {
            server.give("t");
            given += 1;
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(implicit); // so that a starved worker ends too
        (worker.join().unwrap(), given)
    });
    for r in &mut readers {
        let _ = r.kill();
        let _ = r.wait();
    }
    assert_eq!(kind, Kind::Pool(b't'), "none of {given} tokens");
}

/// The server closes the terminal while a worker waits and another holds a
/// token: the waiter goes on without one, and nothing panics.
#[test]
fn hang_up_falls_back() {
    let Some(mut server) = Server::start(1, &[]) else { return };
    let c = Client::open(&server.path).unwrap();
    let _implicit = c.acquire();
    let held = c.acquire();
    assert_eq!(held.kind, Kind::Pool(b'a'));
    std::thread::scope(|s| {
        let waiter = s.spawn(|| c.acquire().kind);
        std::thread::sleep(Duration::from_millis(50));
        server.hang_up();
        assert_eq!(waiter.join().unwrap(), Kind::Free);
    });
    drop(held);
    assert!(refused(&server.path).contains("No such file"), "{}", refused(&server.path));
}

/// With echo a returned token would come round twice; such a terminal is
/// somebody's session, not a job server. It is left as it was.
#[test]
fn refuses_a_terminal_not_in_raw_mode() {
    let Some(server) = Server::start(0, &["cooked"]) else { return };
    let e = refused(&server.path);
    assert!(e.contains("not in raw mode (no `-echo`)"), "{e}");
}

#[test]
fn refuses_other_file_types_by_name() {
    let dir = std::env::temp_dir().join(format!("kiln-xtask-jobs-types-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("file");
    std::fs::write(&file, "++").unwrap();
    let other = "not a fifo or a terminal device";
    assert_eq!(refused(&file), format!("a regular file, {other}"));
    assert_eq!(refused(&dir), format!("a directory, {other}"));
    assert_eq!(refused(Path::new("/dev/null")), format!("a character device, {other}"));
    assert_eq!(refused(Path::new("/dev/zero")), format!("a character device, {other}"));
    assert!(refused(&dir.join("gone")).contains("No such file"));
    assert_eq!(std::fs::read(&file).unwrap(), b"++", "nothing was written to it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn raw_mode_needs_every_setting() {
    let raw = "speed 38400 baud; line = 0;\nintr = ^C; min = 1; time = 0;\n\
               -istrip -inlcr -igncr -icrnl -ixon\n-opost\n-isig -icanon -iexten -echo -echonl\n";
    assert_eq!(not_raw(raw), None);
    assert_eq!(not_raw(&raw.replace("-echo ", "echo ")), Some("-echo"));
    assert_eq!(not_raw(&raw.replace("-icanon", "icanon")), Some("-icanon"));
    assert_eq!(not_raw(&raw.replace("min = 1;", "min = 10;")), Some("min = 1"));
    assert_eq!(not_raw(&raw.replace("time = 0;", "time = 5;")), Some("time = 0"));
    assert_eq!(not_raw(""), Some("-echo"));
}

/// `refill` never writes into a server it does not own and `status` never
/// reads from it: afterwards the same tokens lie there and none came back.
#[test]
fn refill_is_refused_and_status_reads_nothing() {
    let Some(mut server) = Server::start(3, &[]) else { return };
    assert_eq!(Channel::of(&server.path).unwrap(), Channel::Terminal);
    for target in [None, Some(5)] {
        let e = refill(&server.path, target).unwrap_err().to_string();
        assert!(e.contains("a managed job server"), "{e}");
    }
    let path = server.path.display().to_string();
    let cli = |cmd: &str| jobserver_cmd([cmd, "--fifo", &path, "--jobs=9"].map(str::to_owned));
    let e = cli("refill").unwrap_err();
    assert!(e.contains("refills its pool itself"), "{e}");
    let line = cli("status").unwrap().unwrap();
    assert!(line.contains("ask that server"), "{line}");
    assert_eq!(server.settle(3), ("abc".into(), 0));
    for cmd in ["status", "refill"] {
        let e = jobserver_cmd([cmd, "--fifo=/dev/null"].map(str::to_owned)).unwrap_err();
        assert!(e.contains("a character device, not a fifo"), "{e}");
    }
}

const LEADER: &str = "KILN_XTASK_TERMINAL_LEADER";

/// The re-executed side of [`does_not_take_the_terminal`].
#[test]
fn leader_probe() {
    let Some(path) = std::env::var_os(LEADER) else { return };
    // After the name in parentheses: state, ppid, pgrp, session, tty_nr.
    let ids = || {
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
        let rest = stat.rsplit_once(')').unwrap().1.to_owned();
        let f: Vec<i64> = rest.split_whitespace().skip(1).map_while(|w| w.parse().ok()).collect();
        (f[2], f[3])
    };
    assert_eq!(ids(), (i64::from(std::process::id()), 0), "leads a session without a terminal");
    let _client = Client::open(Path::new(&path)).unwrap();
    assert_eq!(ids().1, 0, "the job server became the controlling terminal");
}

/// An xtask that leads a session without a controlling terminal does not
/// get the server's as one, even where the server's session does not hold it.
#[test]
fn does_not_take_the_terminal() {
    let Some(server) = Server::start(1, &["unowned"]) else { return };
    let out = Command::new("setsid")
        .arg("--wait")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "jobs::terminal_tests::leader_probe", "--nocapture"])
        .env(LEADER, &server.path)
        .output();
    let Ok(out) = out else {
        eprintln!("setsid not installed; skipping");
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}
