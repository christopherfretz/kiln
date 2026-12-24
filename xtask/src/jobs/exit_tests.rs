//! The normal end of a process (`spec/harness.md` "Jobserver"; WP-5979):
//! each test re-executes this test binary as a probe whose helper thread has
//! taken a token that nobody waits for any more when the process ends, and
//! counts the pool afterwards. The order is forced
//! ([`super::tests::hold_a_read_token`]), so no luck is needed to meet it.

use super::terminal_tests::Server;
use super::{Client, Kind, refill};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const PROBE: &str = "KILN_XTASK_EXIT_PROBE";
/// See [`super::tests::hold_a_read_token`]; far longer than an exit takes.
const HOLD: &str = "KILN_XTASK_TEST_HOLD_MS";
const HOLD_MS: &str = "700";
/// How long any one wait may take (a loaded machine).
const DEADLINE: Duration = Duration::from_secs(60);

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < DEADLINE, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A worker waits for a token, `then` runs, and the worker gets the implicit
/// token: the helper's read has nobody left to read for.
fn abandon_a_read(client: &Client, then: impl FnOnce()) {
    let implicit = client.acquire();
    assert_eq!(implicit.kind, Kind::Implicit);
    let pool = client.pool.as_ref().unwrap();
    std::thread::scope(|s| {
        let worker = s.spawn(|| client.acquire().kind);
        wait_until("the helper's read", || pool.lock().reading);
        then();
        drop(implicit);
        assert_eq!(worker.join().unwrap(), Kind::Implicit);
    });
}

/// The re-executed side: does nothing in a normal test run. Its value is the
/// way the command ends; it says on a file that it wants a token.
#[test]
fn probe() {
    let Some(end) = std::env::var_os(PROBE) else { return };
    let (end, wants) = (PathBuf::from(&end), PathBuf::from(end).with_extension("wants"));
    let command = || {
        abandon_a_read(super::global(), || {
            std::fs::write(&wants, "").unwrap();
            wait_until("the helper to take the token", super::tests::holds_a_read_token);
        });
        assert!(!end.ends_with("panic"), "the command panics");
        ExitCode::SUCCESS
    };
    let _ = super::finish(command);
    // At once, as `main` does: no test harness work in between.
    std::process::exit(0);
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
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "jobs::exit_tests::probe", "--nocapture", "--test-threads=1", "-q"])
        .env(PROBE, dir.join(end))
        .env(HOLD, HOLD_MS)
        .env("MAKEFLAGS", format!("--jobserver-auth=fifo:{}", pool.display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let wants = dir.join(end).with_extension("wants");
    wait_until("the probe to want a token", || {
        assert!(child.try_wait().unwrap().is_none(), "the probe ended early");
        wants.exists()
    });
    give();
    let out = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.success(), end != "panic", "{} ({stderr})", out.status);
    let _ = std::fs::remove_dir_all(&dir);
}

fn fifo(end: &str) {
    let path = std::env::temp_dir().join(format!("kiln-xtask-exit-{}-{end}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    assert!(Command::new("mkfifo").arg(&path).status().unwrap().success(), "mkfifo");
    let mut holder = OpenOptions::new().read(true).write(true).open(&path).unwrap();
    run(&path, end, || holder.write_all(b"+").unwrap());
    assert_eq!(refill(&path, None).unwrap().idle, 1, "the token went with the process");
    drop(holder);
    let _ = std::fs::remove_file(&path);
}

fn terminal(end: &str) {
    let Some(mut server) = Server::start(0, &[]) else { return };
    let path = server.path.clone();
    run(&path, end, || server.give("t"));
    assert_eq!(server.settle(1), ("t".into(), 1), "the token went with the process");
}

#[test]
fn a_read_token_is_back_at_the_end() {
    fifo("return");
}

#[test]
fn a_read_token_is_back_after_a_panic() {
    fifo("panic");
}

#[test]
fn terminal_a_read_token_is_back_at_the_end() {
    terminal("return");
}

#[test]
fn terminal_a_read_token_is_back_after_a_panic() {
    terminal("panic");
}

/// The process gives a token back while the helper sleeps in a read that
/// nobody needs. The server gives the token out again a moment later, so the
/// helper would take it while the process ends: no read may be open then.
#[test]
fn a_token_that_comes_round_finds_no_open_read() {
    let Some(mut server) = Server::start(1, &["late"]) else { return };
    let client = Client::open(&server.path).unwrap();
    let implicit = client.acquire();
    let held = client.acquire();
    assert_eq!((implicit.kind, held.kind), (Kind::Implicit, Kind::Pool(b'a')));
    drop(implicit);
    abandon_a_read(&client, || ());
    drop(held);
    assert_eq!(client.release_all(), 0);
    assert!(!client.pool.as_ref().unwrap().lock().reading, "the helper still reads");
    assert_eq!(server.settle(1), ("a".into(), 2), "back twice: by the worker, by the helper");
}

/// An empty pool does not hold up the end: a helper asleep in its read has
/// no token to wait for. The least of several, for a loaded machine.
#[test]
fn an_empty_pool_does_not_delay_the_end() {
    let path = std::env::temp_dir().join(format!("kiln-xtask-exit-{}-empty", std::process::id()));
    let _ = std::fs::remove_file(&path);
    assert!(Command::new("mkfifo").arg(&path).status().unwrap().success(), "mkfifo");
    let least = (0..10).map(|_| {
        let client = Client::open(&path).unwrap();
        abandon_a_read(&client, || ());
        let start = Instant::now();
        assert_eq!(client.release_all(), 0);
        start.elapsed()
    });
    let least = least.min().unwrap();
    assert!(least < super::HELPER_SETTLE / 2, "{least:?}");
    let _ = std::fs::remove_file(&path);
}
