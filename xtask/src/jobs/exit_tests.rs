//! The normal end of a process (`spec/harness.md` "Jobserver"; WP-5979):
//! each test re-executes this test binary as a probe whose helper thread has
//! taken a token that nobody waits for any more when the process ends, and
//! counts the pool afterwards. The order is forced
//! ([`super::tests::hold_a_read_token`]), so no luck is needed to meet it.

use super::signal_tests::{end_with_the_test, has_thread, send, stub};
use super::terminal_tests::Server;
use super::tests::{PATIENT, a_thread_waits_on, wait_for_the_helper, wait_until};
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
/// The server hangs up while two tokens are held, then it returns. First the
/// helper's read fails, or first a write.
const HANG_UP_READ: &str = "hang-up-read";
const HANG_UP_WRITE: &str = "hang-up-write";
/// The same, and stderr's reader is gone.
const HANG_UP_READ_DEAD: &str = "hang-up-read-dead";
const HANG_UP_WRITE_DEAD: &str = "hang-up-write-dead";
/// The same as the second, and stderr is a full pipe that nobody reads.
const HANG_UP_WRITE_FULL: &str = "hang-up-write-full";
/// The same, and the tokens are still held at the end.
const HANG_UP_END_FULL: &str = "hang-up-end-full";

/// The re-executed side: does nothing in a normal test run. Files in its
/// directory tell the test how far it is.
#[test]
fn probe() {
    let Some(end) = std::env::var_os(PROBE).map(PathBuf::from) else { return };
    let (dir, end) = (end.parent().unwrap(), end.file_name().unwrap().to_str().unwrap());
    end_with_the_test();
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
        if end.starts_with("hang-up") {
            hang_up(client, end, wants);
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

/// The `hang-up` ends of the command.
fn hang_up(client: &'static Client, end: &str, wants: impl FnOnce()) {
    let pool = client.pool.as_ref().unwrap();
    let implicit = client.acquire();
    let held = [client.acquire(), client.acquire()];
    assert!(held.iter().all(|t| matches!(t.kind, Kind::Pool(_))));
    if end.starts_with(HANG_UP_READ) {
        std::thread::scope(|s| {
            let worker = s.spawn(|| client.acquire().kind);
            wait_for_the_helper(client);
            wants();
            let helper = pool.lock().helper_proc.clone().unwrap();
            wait_until("the helper's end", || !helper.exists());
            drop(held);
            drop(implicit);
            assert_eq!(worker.join().unwrap(), Kind::Implicit);
        });
        return;
    }
    if end.ends_with("full") {
        std::thread::spawn(|| while std::io::stderr().write_all(&[b' '; 4096]).is_ok() {});
        wait_until("a full stderr", || a_thread_waits_on(2));
    }
    wants();
    wait_until("the hang-up", || !pool.path.exists());
    if end == HANG_UP_END_FULL {
        std::mem::forget((held, implicit));
        return;
    }
    let worker = std::thread::spawn(move || drop(held));
    if end != HANG_UP_WRITE_FULL {
        worker.join().unwrap();
    }
    wait_until("the failed write", || pool.lock().broken);
    drop(implicit);
    assert_eq!(client.acquire().kind, Kind::Implicit);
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
    let hangs_up = end.starts_with("hang-up");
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
        .envs((!hangs_up).then_some((HOLD, &dir)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_until("the probe to want a token", || {
        assert!(child.try_wait().unwrap().is_none(), "the probe ended early");
        dir.join("wants").exists()
    });
    if end.ends_with("dead") {
        drop(child.stderr.take());
    }
    give();
    if !hangs_up {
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
    if end.ends_with("full") {
        wait_until("the probe's end", || child.try_wait().unwrap().is_some());
    }
    let out = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let panicked = std::fs::read_to_string(dir.join("panicked")).unwrap_or_default();
    if end == PANIC_SIGNAL {
        assert_eq!(out.status.signal(), Some(15), "{} ({stderr})", out.status);
    } else {
        assert_eq!(out.status.success(), end != PANIC, "{} ({stderr})", out.status);
    }
    assert_eq!(panicked.is_empty(), end == RETURN || hangs_up, "{panicked}");
    if [HANG_UP_READ, HANG_UP_WRITE].contains(&end) {
        assert_eq!(stderr.matches("one child at a time").count(), 1, "{stderr}");
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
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

fn hangs_up(end: &str) {
    let Some(mut server) = Server::start(2, &[]) else { return };
    let path = server.path.clone();
    run(&path, end, || server.hang_up());
}

/// One warning, not one for each token held.
#[test]
fn a_hang_up_is_reported_once() {
    hangs_up(HANG_UP_READ);
    hangs_up(HANG_UP_WRITE);
}

#[test]
fn a_hang_up_with_a_dead_stderr_does_not_panic() {
    hangs_up(HANG_UP_READ_DEAD);
    hangs_up(HANG_UP_WRITE_DEAD);
}

/// The worker whose warning blocks does not hold the pool's lock.
#[test]
fn a_hang_up_with_a_full_stderr_holds_up_nobody() {
    hangs_up(HANG_UP_WRITE_FULL);
}

/// Nor does the end of the process wait for its own warning.
#[test]
fn a_hang_up_with_a_full_stderr_does_not_hold_up_the_end() {
    hangs_up(HANG_UP_END_FULL);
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

/// An empty pool delays the end by the short limit only, not by the ones for a
/// helper that is awake: those are far above what a loaded machine needs.
#[test]
fn an_empty_pool_does_not_delay_the_end() {
    const WAIT: Duration = Duration::from_millis(200);
    let pool = Fifo::new("empty");
    let client = Client::open_with(&pool.0, Settle { asleep: WAIT, ..PATIENT }).unwrap();
    abandon_a_read(&client, || ());
    let start = Instant::now();
    assert_eq!(client.release_all(), 0);
    let took = start.elapsed();
    let state = || {
        let st = client.pool.as_ref().unwrap().lock();
        (st.reading, st.given_back)
    };
    let end = state();
    assert!(end.0, "the read is still open");
    assert!(took >= WAIT && took < PATIENT.awake / 2, "{took:?}");
    // The signal path may come here again: the time has run already.
    assert_eq!(client.release_all(), 0);
    assert_eq!(state(), end);
}

/// The helper may take a token that this process never had, from another
/// client of a fifo, although it looked asleep when the end began.
#[test]
fn a_token_of_another_client_finds_no_open_read() {
    let pool = Fifo::new("other");
    let mut other = OpenOptions::new().read(true).write(true).open(&pool.0).unwrap();
    let client = Client::open_with(&pool.0, PATIENT).unwrap();
    abandon_a_read(&client, || ());
    let reading = std::thread::scope(|s| {
        s.spawn(|| {
            wait_until("the end", || client.pool.as_ref().unwrap().lock().released);
            other.write_all(b"o").unwrap();
        });
        assert_eq!(client.release_all(), 0);
        client.pool.as_ref().unwrap().lock().reading
    });
    assert!(!reading, "the helper still reads");
    let mut byte = [0];
    other.read_exact(&mut byte).unwrap();
    assert_eq!(&byte, b"o");
}
