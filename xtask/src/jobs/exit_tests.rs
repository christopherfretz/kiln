//! The normal end of a process (`spec/harness.md` "Jobserver"; WP-5979):
//! each test re-executes this test binary as a probe whose helper thread has
//! taken a token that nobody waits for any more when the process ends, and
//! counts the pool afterwards. The order is forced
//! ([`super::tests::hold_a_read_token`]), so no luck is needed to meet it.

use super::signal_tests::{has_thread, send, stub};
use super::terminal_tests::Server;
use super::tests::{PATIENT, wait_for_the_helper, wait_until};
use super::{Client, Kind, Settle, refill};
use std::fs::OpenOptions;
use std::io::{Read as _, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const PROBE: &str = "KILN_XTASK_EXIT_PROBE";
/// The directory of [`super::tests::hold_a_read_token`].
const HOLD: &str = "KILN_XTASK_TEST_HOLD";

/// A worker waits for a token, `then` runs, and the worker gets the implicit
/// token: the helper's read has nobody left to read for.
fn abandon_a_read(client: &Client, then: impl FnOnce()) {
    let implicit = client.acquire();
    assert_eq!(implicit.kind, Kind::Implicit);
    std::thread::scope(|s| {
        let worker = s.spawn(|| client.acquire().kind);
        wait_for_the_helper(client);
        then();
        drop(implicit);
        assert_eq!(worker.join().unwrap(), Kind::Implicit);
    });
}

/// How the probe's command ends.
const RETURN: &str = "return";
const PANIC: &str = "panic";
/// It panics, and SIGTERM comes while the helper's token is waited for.
const PANIC_SIGNAL: &str = "panic-signal";
/// It returns after the server has hung up, with a dead stderr.
const HANG_UP: &str = "hang-up";

/// The re-executed side: does nothing in a normal test run. Files in its
/// directory tell the test how far it is.
#[test]
fn probe() {
    let Some(end) = std::env::var_os(PROBE).map(PathBuf::from) else { return };
    let (dir, end) = (end.parent().unwrap(), end.file_name().unwrap().to_str().unwrap());
    let flags = std::env::var("MAKEFLAGS").unwrap();
    let path = super::path_from_makeflags(&flags).unwrap();
    super::GLOBAL.set(Client::open_with(&path, PATIENT).unwrap()).unwrap();
    let hook = std::panic::take_hook();
    let panicked = dir.join("panicked");
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::fs::write(&panicked, info.to_string());
        hook(info);
    }));
    let client = super::global();
    let wants = || std::fs::write(dir.join("wants"), "").unwrap();
    let command = || {
        if end == HANG_UP {
            hang_up(client, wants);
            return ExitCode::SUCCESS;
        }
        if end == PANIC_SIGNAL {
            // Keeps the cleanup busy, so that the panic would win the race.
            let step = dir.to_owned();
            std::thread::spawn(move || {
                let mut step = stub(&step, "step", "trap '' TERM;", "");
                crate::util::process::run_step(&mut step, false)
            });
            wait_until("the step", || crate::util::process::live_children() == 1);
        }
        abandon_a_read(client, || {
            wants();
            wait_until("the helper to take the token", super::tests::holds_a_read_token);
        });
        assert_eq!(end, RETURN, "the command panics");
        ExitCode::SUCCESS
    };
    let _ = super::finish(command);
    // At once, as `main` does: no test harness work in between.
    std::process::exit(0);
}

/// The server closes the terminal while a token is held and another waited
/// for: the read and the write that then fail each say so on a dead stderr.
fn hang_up(client: &Client, wants: impl FnOnce()) {
    let implicit = client.acquire();
    let held = client.acquire();
    assert_eq!((implicit.kind, held.kind), (Kind::Implicit, Kind::Pool(b'a')));
    std::thread::scope(|s| {
        let worker = s.spawn(|| client.acquire().kind);
        wait_for_the_helper(client);
        wants();
        let helper = client.pool.as_ref().unwrap().lock().helper_proc.clone().unwrap();
        wait_until("the helper's end", || !helper.exists());
        drop(held);
        drop(implicit);
        assert_eq!(worker.join().unwrap(), Kind::Implicit);
    });
}

/// Removes a probe's directory.
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs the probe on `pool` and calls `give` once it wants a token.
fn run(pool: &Path, end: &str, give: impl FnOnce()) {
    let dir = std::env::temp_dir().join(format!(
        "kiln-xtask-exit-{}-{end}-{}",
        std::process::id(),
        pool.display().to_string().replace('/', "_")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _rm = Cleanup(dir.clone());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "jobs::exit_tests::probe", "--nocapture", "--test-threads=1", "-q"])
        .env(PROBE, dir.join(end))
        .env("KILN_XTASK_TEST_SIGNAL_MS", "60000,1500,60000")
        .env("MAKEFLAGS", format!("--jobserver-auth=fifo:{}", pool.display()))
        .envs((end != HANG_UP).then_some((HOLD, &dir)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_until("the probe to want a token", || {
        assert!(child.try_wait().unwrap().is_none(), "the probe ended early");
        dir.join("wants").exists()
    });
    if end == HANG_UP {
        drop(child.stderr.take());
    }
    give();
    if end != HANG_UP {
        // The end has begun, or is over already: that is the fault.
        wait_until("the end to begin", || {
            dir.join("releasing").exists() || child.try_wait().unwrap().is_some()
        });
        if end == PANIC_SIGNAL {
            send(child.id(), 15);
            wait_until("the cleanup", || has_thread(child.id(), super::CLEANUP_THREAD));
        }
        // Time to end for a process that does not wait for its helper.
        std::thread::sleep(Duration::from_millis(100));
        std::fs::write(dir.join("go"), "").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let panicked = std::fs::read_to_string(dir.join("panicked")).unwrap_or_default();
    if end == PANIC_SIGNAL {
        assert_eq!(out.status.signal(), Some(15), "{} ({stderr})", out.status);
    } else {
        assert_eq!(out.status.success(), end != PANIC, "{} ({stderr})", out.status);
    }
    assert_eq!(panicked.is_empty(), [RETURN, HANG_UP].contains(&end), "{panicked}");
}

fn fifo(end: &str) {
    let pool = Fifo::new(end);
    let mut holder = OpenOptions::new().read(true).write(true).open(&pool.0).unwrap();
    run(&pool.0, end, || holder.write_all(b"+").unwrap());
    assert_eq!(refill(&pool.0, None).unwrap().idle, 1, "the token went with the process");
}

fn terminal(end: &str) {
    let Some(mut server) = Server::start(0, &[]) else { return };
    let path = server.path.clone();
    run(&path, end, || server.give("t"));
    assert_eq!(server.settle(1, 1), ("t".into(), 1), "the token went with the process");
}

#[test]
fn a_read_token_is_back_at_the_end() {
    fifo(RETURN);
}

#[test]
fn a_read_token_is_back_after_a_panic() {
    fifo(PANIC);
}

#[test]
fn terminal_a_read_token_is_back_at_the_end() {
    terminal(RETURN);
}

#[test]
fn terminal_a_read_token_is_back_after_a_panic() {
    terminal(PANIC);
}

/// SIGTERM while a panicking command's process waits for its helper: the
/// status is the signal's, not the panic's 101.
#[test]
fn a_signal_during_the_wait_after_a_panic_wins() {
    fifo(PANIC_SIGNAL);
}

/// Neither message about the lost server panics on a dead stderr.
#[test]
fn a_hang_up_with_a_dead_stderr_does_not_panic() {
    let Some(mut server) = Server::start(1, &[]) else { return };
    let path = server.path.clone();
    run(&path, HANG_UP, || server.hang_up());
}

/// The process gives a token back while the helper sleeps in a read that
/// nobody needs. The server gives the token out again a moment later, so the
/// helper would take it while the process ends: no read may be open then.
#[test]
fn a_token_that_comes_round_finds_no_open_read() {
    let Some(mut server) = Server::start(1, &["late"]) else { return };
    let client = Client::open_with(&server.path, PATIENT).unwrap();
    let implicit = client.acquire();
    let held = client.acquire();
    assert_eq!((implicit.kind, held.kind), (Kind::Implicit, Kind::Pool(b'a')));
    drop(implicit);
    abandon_a_read(&client, || ());
    drop(held);
    assert_eq!(client.release_all(), 0);
    assert!(!client.pool.as_ref().unwrap().lock().reading, "the helper still reads");
    assert_eq!(server.settle(1, 2), ("a".into(), 2), "back twice: by the worker, by the helper");
}

/// A fifo of the test's own, removed on drop.
struct Fifo(PathBuf);
impl Fifo {
    fn new(tag: &str) -> Self {
        let name = format!("kiln-xtask-exit-{}-{tag}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        assert!(Command::new("mkfifo").arg(&path).status().unwrap().success(), "mkfifo");
        Self(path)
    }
}
impl Drop for Fifo {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// An empty pool does not hold up the end: a helper that waits in its read
/// has no token to wait for. The limits are far above what a loaded machine
/// needs to see that.
#[test]
fn an_empty_pool_does_not_delay_the_end() {
    let pool = Fifo::new("empty");
    let client = Client::open_with(&pool.0, PATIENT).unwrap();
    abandon_a_read(&client, || ());
    let start = Instant::now();
    assert_eq!(client.release_all(), 0);
    assert!(client.pool.as_ref().unwrap().lock().reading, "the read is still open");
    assert!(start.elapsed() < PATIENT.awake / 2, "{:?}", start.elapsed());
}

/// Unless a token was given back a moment ago, on a fifo as on a terminal:
/// the helper may have taken it and be held up in the read. Here another
/// client took it, so nothing ends the wait but its limit.
#[test]
fn a_token_just_given_back_to_a_fifo_is_waited_for() {
    const WAIT: Duration = Duration::from_secs(1);
    let pool = Fifo::new("back");
    let mut other = OpenOptions::new().read(true).write(true).open(&pool.0).unwrap();
    other.write_all(b"+").unwrap();
    let client = Client::open_with(&pool.0, Settle { comes_round: WAIT, ..PATIENT }).unwrap();
    let implicit = client.acquire();
    let held = client.acquire();
    assert_eq!((implicit.kind, held.kind), (Kind::Implicit, Kind::Pool(b'+')));
    drop(implicit);
    let back = Instant::now();
    drop(held);
    other.read_exact(&mut [0]).unwrap();
    abandon_a_read(&client, || ());
    assert_eq!(client.release_all(), 0);
    assert!(back.elapsed() >= WAIT, "{:?}", back.elapsed());
}
