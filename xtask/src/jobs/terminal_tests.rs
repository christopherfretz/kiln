//! The jobserver client over a terminal device (`spec/harness.md`
//! "Jobserver"; WP-5979). A pseudo-terminal pair needs `ioctl`s, which
//! xtask cannot call (`forbid(unsafe_code)`), so a helper process
//! (`xtask/fixtures/terminal-job-server.py`) holds the server's side. Its
//! tokens are distinct bytes: a byte that no client had read, one written
//! twice, and one kept all change what [`Server::settle`] answers.

use super::tests::{wait_for_the_helper, wait_until};
use super::{Channel, Client, Kind, jobserver_cmd, not_raw, refill};
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Leaves out every test that needs a [`Server`]. CI does not set it.
const OPT_OUT: &str = "KILN_XTASK_NO_TERMINAL_TESTS";

/// The helper process and the path it hands out.
pub(super) struct Server {
    child: Child,
    ask: Option<ChildStdin>,
    answers: BufReader<ChildStdout>,
    pub(super) path: PathBuf,
}

impl Server {
    /// `None` only if [`OPT_OUT`] is set: a test that did not run must not
    /// pass unseen, so a missing python3 fails it.
    pub(super) fn start(tokens: usize, options: &[&str]) -> Option<Self> {
        if std::env::var_os(OPT_OUT).is_some() {
            return None;
        }
        let python = Command::new("python3").arg("--version").output();
        assert!(
            python.is_ok_and(|o| o.status.success()),
            "the terminal job server tests need python3 (set {OPT_OUT}=1 to go without them)"
        );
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

    /// The idle tokens, sorted, once there are at least `n` of them and
    /// clients have written `back` bytes (or after 30 s), and how many bytes
    /// clients ever wrote back.
    pub(super) fn settle(&mut self, n: usize, back: usize) -> (String, usize) {
        let line = self.tell(&format!("settle {n} {back}"));
        let (tokens, back) = line.rsplit_once(' ').unwrap();
        (tokens.to_owned(), back.parse().unwrap())
    }

    pub(super) fn give(&mut self, token: &str) {
        assert_eq!(self.tell(&format!("give {token}")), "given");
    }

    pub(super) fn hang_up(&mut self) {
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
    let (tokens, back) = server.settle(2, 1);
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
        wait_for_the_helper(&c);
        drop(first);
        assert_eq!(h.join().unwrap(), Kind::Implicit);
    });
    assert_eq!(server.settle(0, 0), (String::new(), 0), "a byte nobody had read");
}

#[test]
fn release_all_returns_held_and_spare_bytes() {
    let Some(mut server) = Server::start(3, &[]) else { return };
    let c = Client::open(&server.path).unwrap();
    let _implicit = c.acquire();
    let (a, b) = (c.acquire(), c.acquire());
    assert_eq!((a.kind, b.kind), (Kind::Pool(b'a'), Kind::Pool(b'b')));
    assert_eq!(server.settle(1, 0), ("c".into(), 0));
    assert_eq!(c.release_all(), 2);
    assert_eq!(c.release_all(), 0, "idempotent");
    drop((a, b));
    assert_eq!(c.acquire().kind, Kind::Free);
    assert_eq!(server.settle(3, 2), ("abc".into(), 2));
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
    assert_eq!(server.settle(1, 1), ("a".into(), 1));
}

/// Other processes of the same run block in `read` on the terminal, and
/// tokens keep coming, each only once everybody waits again. A waiting worker
/// gets its turn among them: about one token in four. A helper that only
/// looked now and then would not wait there, and get about none, because a
/// sleeping reader keeps every look out.
#[test]
fn a_waiter_is_not_starved_by_blocked_readers() {
    const READERS: usize = 3;
    const TOKENS: usize = 60;
    let Some(mut server) = Server::start(0, &[]) else { return };
    let taken = std::env::temp_dir().join(format!("kiln-xtask-readers-{}", std::process::id()));
    let _ = std::fs::remove_file(&taken);
    // Not `Client`s: each keeps what it gets.
    let mut readers: Vec<Child> = (0..READERS)
        .map(|_| {
            let terminal = super::open_terminal(&server.path).unwrap();
            let out = std::fs::OpenOptions::new().append(true).create(true).open(&taken).unwrap();
            Command::new("cat").stdin(terminal).stdout(out).spawn().unwrap()
        })
        .collect();
    let reads = |pid: u32| {
        let file = |f| std::fs::read_to_string(format!("/proc/{pid}/{f}")).unwrap_or_default();
        super::waits_in_read(&file("stat"), &file("syscall"), 0) // its stdin
    };
    let all_read = || readers.iter().all(|r| reads(r.id()));
    let c = Client::open(&server.path).unwrap();
    let implicit = c.acquire();
    let result = std::thread::scope(|s| {
        // It keeps its token: one given back before the thread has ended would
        // go to a reader, and the loop would go on without a worker.
        let worker = s.spawn(|| c.acquire());
        // Its panic must not leave the worker waiting: `scope` joins it.
        let given = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for given in 0..TOKENS {
                wait_until("the readers", all_read);
                wait_for_the_helper(&c);
                server.give("t");
                wait_until("the token to be taken", || {
                    worker.is_finished()
                        || std::fs::metadata(&taken).is_ok_and(|m| m.len() == given as u64 + 1)
                });
                if worker.is_finished() {
                    return given + 1;
                }
            }
            TOKENS
        }));
        drop(implicit); // so that a starved worker ends too
        (worker.join().unwrap().kind, given)
    });
    for r in &mut readers {
        let _ = r.kill();
        let _ = r.wait();
    }
    let _ = std::fs::remove_file(&taken);
    let given = result.1.expect("everybody waits for each token");
    assert_eq!(result.0, Kind::Pool(b't'), "none of {given} tokens");
}

/// The server closes the terminal while four workers wait and another holds a
/// token. The waiters neither hang nor start all at once: they take turns with
/// the implicit token, and the lost server's token is not handed on.
#[test]
fn after_a_hang_up_one_child_runs_at_a_time() {
    let Some(mut server) = Server::start(1, &[]) else { return };
    let c = Client::open(&server.path).unwrap();
    let implicit = c.acquire();
    let held = c.acquire();
    assert_eq!((implicit.kind, held.kind), (Kind::Implicit, Kind::Pool(b'a')));
    let (live, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let work = || {
        let token = c.acquire();
        let n = live.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(n, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(5));
        live.fetch_sub(1, Ordering::SeqCst);
        token.kind
    };
    let pool = c.pool.as_ref().unwrap();
    std::thread::scope(|s| {
        let mut workers: Vec<_> = (0..4).map(|_| s.spawn(work)).collect();
        wait_until("the workers", || pool.lock().waiters == 4);
        wait_for_the_helper(&c);
        server.hang_up();
        wait_until("the failed read", || pool.lock().broken);
        // One that comes later waits its turn too.
        workers.push(s.spawn(work));
        wait_until("the late worker", || {
            pool.lock().waiters == 5 || peak.load(Ordering::SeqCst) > 0
        });
        drop(held);
        drop(implicit);
        for w in workers {
            assert_eq!(w.join().unwrap(), Kind::Implicit);
        }
    });
    assert_eq!(peak.load(Ordering::SeqCst), 1);
    assert_eq!(c.release_all(), 0);
    assert!(refused(&server.path).contains("No such file"), "{}", refused(&server.path));
}

/// After the end has begun, the helper takes no token more, though two more
/// workers had asked for one: the token it gets is back once, not three times.
#[test]
fn the_helper_begins_no_read_after_the_end() {
    let Some(mut server) = Server::start(0, &[]) else { return };
    let c = Client::open(&server.path).unwrap();
    let _implicit = c.acquire();
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..3).map(|_| s.spawn(|| c.acquire().kind)).collect();
        wait_until("the workers", || c.pool.as_ref().unwrap().lock().requested == 3);
        wait_for_the_helper(&c);
        assert_eq!(c.release_all(), 0);
        for w in workers {
            assert_eq!(w.join().unwrap(), Kind::Free);
        }
    });
    server.give("t");
    assert_eq!(server.settle(1, 1), ("t".into(), 1));
}

/// Python code after `js`, the job server client of
/// `scripts/neon-intrinsic-census.py`, has opened the server's terminal.
fn census_client(server: &Server, code: &str) -> Child {
    const LOAD: &str = "
import importlib.util, sys
spec = importlib.util.spec_from_file_location('census', sys.argv[1])
census = importlib.util.module_from_spec(spec)
spec.loader.exec_module(census)
js = census.Jobserver()
";
    Command::new("python3")
        .args(["-B", "-c", &format!("{LOAD}{code}")])
        .arg(crate::util::repo_root().join("scripts/neon-intrinsic-census.py"))
        .env("MAKEFLAGS", format!("--jobserver-auth=fifo:{}", server.path.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// `scripts/neon-intrinsic-census.py` is a client of its own. Its workers
/// take turns with the implicit token too once the server has gone, after one
/// warning.
#[test]
fn the_census_script_goes_on_one_at_a_time_after_a_hang_up() {
    const RUN: &str = r#"
import threading, time
implicit, held = js.acquire(), js.acquire()
assert (implicit, held) == (None, b"a"), (implicit, held)
lock, live, peak, done = threading.Lock(), 0, 0, 0
def work():
    global live, peak, done
    token = js.acquire()
    with lock:
        live += 1
        peak = max(peak, live)
    time.sleep(0.02)
    with lock:
        live -= 1
        done += 1
    js.release(token)
workers = [threading.Thread(target=work, daemon=True) for _ in range(4)]
for w in workers:
    w.start()
print("ready", flush=True)
sys.stdin.readline()
js.release(held)
time.sleep(0.1)
print("before the implicit token is free:", peak)
js.release(implicit)
for w in workers:
    w.join(60)
print("peak", peak, "done", done)
"#;
    let Some(mut server) = Server::start(1, &[]) else { return };
    let mut script = census_client(&server, RUN);
    let mut out = BufReader::new(script.stdout.take().unwrap());
    let mut text = String::new();
    out.read_line(&mut text).unwrap();
    server.hang_up();
    writeln!(script.stdin.take().unwrap()).unwrap();
    std::io::Read::read_to_string(&mut out, &mut text).unwrap();
    let end = script.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&end.stderr);
    let want = "ready\nbefore the implicit token is free: 0\npeak 1 done 4\n";
    assert_eq!((text.as_str(), end.status.success()), (want, true), "{stderr}");
    assert_eq!(stderr.matches("one compiler at a time").count(), 1, "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
}

/// With echo a returned token would come round twice; such a terminal is
/// somebody's session, not a job server. It is left as it was.
#[test]
fn refuses_a_terminal_not_in_raw_mode() {
    let Some(server) = Server::start(0, &["cooked"]) else { return };
    let e = refused(&server.path);
    assert!(e.contains("not in raw mode (no `-echo`)"), "{e}");
}

/// A terminal that doubles the byte 0xff makes two tokens of one. Both
/// clients refuse it.
#[test]
fn refuses_a_terminal_that_doubles_a_byte() {
    let Some(server) = Server::start(0, &["parmrk"]) else { return };
    let e = refused(&server.path);
    assert!(e.contains("not in raw mode (no `-parmrk`)"), "{e}");
    let out = census_client(&server, "print(js.fd)").wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "None\n");
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot use job server"));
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
               -istrip -inlcr -igncr -icrnl -ixon -parmrk\n-opost\n\
               -isig -icanon -iexten -echo -echonl\n";
    assert_eq!(not_raw(raw), None);
    let flags: Vec<&str> = raw.split_whitespace().filter(|w| w.starts_with('-')).collect();
    assert_eq!(flags.len(), 12);
    for flag in flags {
        let set =
            raw.split(' ').map(|w| w.split('\n').map(|w| if w == flag { &w[1..] } else { w }));
        let set: Vec<String> = set.map(|line| line.collect::<Vec<_>>().join("\n")).collect();
        assert_eq!(not_raw(&set.join(" ")), Some(flag));
    }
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
    assert_eq!(server.settle(3, 0), ("abc".into(), 0));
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
        .output()
        .expect("setsid (util-linux)");
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}
