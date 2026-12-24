//! The jobserver client of `scripts/neon-intrinsic-census.py`, which is one of
//! its own (`spec/harness.md` "Jobserver"; WP-5979, WP-6078). The tests load the
//! script as a Python module and run code on its client.

use super::refill;
use super::signal_tests::{SIGHUP, SIGINT, SIGTERM, send};
use super::terminal_tests::Server;
use super::tests::{fifo, wait_until};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};

const SIGALRM: i32 = 14;

/// Python code after `js`, the script's client, has opened `pool`.
fn census_client(pool: &Path, code: &str) -> Child {
    census_command("python3", pool, code).spawn().unwrap()
}

/// [`census_client`], where `python` can be a command that runs its arguments.
fn census_command(python: &str, pool: &Path, code: &str) -> Command {
    const LOAD: &str = "
import importlib.util, sys
spec = importlib.util.spec_from_file_location('census', sys.argv[1])
census = importlib.util.module_from_spec(spec)
spec.loader.exec_module(census)
js = census.Jobserver()
";
    let mut cmd = Command::new(python);
    if python != "python3" {
        cmd.arg("python3");
    }
    cmd.args(["-B", "-c", &format!("{LOAD}{code}")])
        .arg(crate::util::repo_root().join("scripts/neon-intrinsic-census.py"))
        .env("MAKEFLAGS", format!("--jobserver-auth=fifo:{}", pool.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

/// Its workers take turns with the implicit token too once the server has
/// gone, after one warning.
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
    let mut script = census_client(&server.path, RUN);
    let mut out = BufReader::new(script.stdout.take().unwrap());
    let mut text = String::new();
    out.read_line(&mut text).unwrap();
    server.hang_up();
    writeln!(script.stdin.take().unwrap()).unwrap();
    out.read_to_string(&mut text).unwrap();
    let end = script.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&end.stderr);
    let want = "ready\nbefore the implicit token is free: 0\npeak 1 done 4\n";
    assert_eq!((text.as_str(), end.status.success()), (want, true), "{stderr}");
    assert_eq!(stderr.matches("one compiler at a time").count(), 1, "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
}

/// It opens a raw terminal, and none that has a single setting changed.
#[test]
fn the_census_script_refuses_each_setting_that_is_not_raw() {
    const RUN: &str = r#"
import os, termios
assert js.fd is not None
master, slave = os.openpty()
raw = termios.tcgetattr(slave)
raw[0] = raw[1] = raw[3] = 0
raw[6][termios.VMIN], raw[6][termios.VTIME] = 1, 0
def opens(field=0, bit=0, cc=None):
    mode = raw[:6] + [raw[6][:]]
    mode[field] |= bit
    if cc:
        mode[6][cc[0]] = cc[1]
    termios.tcsetattr(slave, termios.TCSANOW, mode)
    assert termios.tcgetattr(slave)[:4] == mode[:4]
    fd = js.open(os.ttyname(slave))
    return fd is not None
assert opens(), "raw"
flags = [(0, f) for f in "ISTRIP INLCR IGNCR ICRNL IXON PARMRK".split()] + [(1, "OPOST")] \
    + [(3, f) for f in "ECHO ECHONL ICANON ISIG IEXTEN".split()]
print("taken with", [name for field, name in flags if opens(field, getattr(termios, name))])
print("taken with", [cc for cc in ((termios.VMIN, 2), (termios.VTIME, 5)) if opens(cc=cc)])
"#;
    let Some(server) = Server::start(0, &[]) else { return };
    let out = census_client(&server.path, RUN).wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "taken with []\ntaken with []\n", "{stderr}");
    assert_eq!(stderr.matches("cannot use job server").count(), 14, "{stderr}");
}

/// Three tokens. Two are held, four workers wait in `read`, and the third is
/// in the state that `LAST` puts it in. Then the test sends its signals.
///
/// The limits are for a machine without load; here the order has to decide.
const KILLED: &str = r#"
import os, signal, threading, time
assert (js.AWAKE, js.UNKNOWN, js.ASLEEP, js.LIMIT) == (2, 0.2, 0.05, 5), "see spec/harness.md"
js.AWAKE = js.UNKNOWN = js.ASLEEP = js.LIMIT = 60
assert js.acquire() is None
held = [js.acquire(), js.acquire()]
real_read, real_write = os.read, os.write
def reads():
    fd = hex(js.fd)
    calls = [open(f"/proc/self/task/{t}/syscall").read().split() for t in os.listdir("/proc/self/task")]
    return sum(c[1:2] == [fd] for c in calls)
def wait_until(ready):
    until = time.monotonic() + 60
    while not ready():
        assert time.monotonic() < until
        time.sleep(0.001)
def work():
    js.acquire()
    if js.ending:
        real_write(1, b"starts\n")
def wait_in_read():
    for _ in range(4):
        threading.Thread(target=work, daemon=True).start()
    wait_until(lambda: reads() == 4)
"#;

/// The end of [`KILLED`]: it waits for the signal.
const WAIT: &str = r#"
print("ready", flush=True)
sys.stdin.readline()
print("goes on", flush=True)
time.sleep(600)
"#;

/// Every worker waits and the third token is held too.
const HELD: &str = "held.append(js.acquire())\nwait_in_read()\n";

/// One worker has read the third token and is slow to say so. The others are
/// asleep. One that asks for a token after the end has begun gets none, though
/// the implicit one is free.
const JUST_READ: &str = r#"
js.ASLEEP = 0.05
last = js.acquire()
taken = threading.Event()
def slow_read(fd, n):
    token = real_read(fd, n)
    if fd == js.fd and not taken.is_set():
        taken.set()
        time.sleep(0.5)
    return token
os.read = slow_read
wait_in_read()
js.release(last)
taken.wait()
js.release(None)
def start():
    wait_until(lambda: js.ending)
    work()
threading.Thread(target=start, daemon=True).start()
"#;

/// One worker is about to write the third token back.
const ON_ITS_WAY_BACK: &str = r#"
last = js.acquire()
writes = threading.Event()
def slow_write(fd, token):
    if threading.current_thread() is releases:
        writes.set()
        time.sleep(0.5)
    return real_write(fd, token)
os.write = slow_write
releases = threading.Thread(target=js.release, args=(last,), daemon=True)
releases.start()
writes.wait()
"#;

/// The compiler of a worker ends while the script does.
const RELEASED_LATE: &str = r#"
held.append(js.acquire())
wait_in_read()
def release():
    wait_until(lambda: js.ending)
    js.release(held[0])
threading.Thread(target=release, daemon=True).start()
"#;

/// Kills the script in `state` with `signals` on `pool`. It ends by itself,
/// with status 1, and no worker starts a compiler meanwhile.
fn kill(pool: &Path, state: &str, signals: &[i32]) {
    let mut script = census_client(pool, &format!("{KILLED}{state}{WAIT}"));
    let mut out = BufReader::new(script.stdout.take().unwrap());
    let mut text = String::new();
    out.read_line(&mut text).unwrap();
    for &signal in signals {
        send(script.id(), signal);
    }
    out.read_to_string(&mut text).unwrap();
    let end = script.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&end.stderr);
    assert_eq!((text.as_str(), end.status.code()), ("ready\n", Some(1)), "{state}: {stderr}");
    assert_eq!(stderr, "", "{state}");
}

/// [`kill`] over a fifo and over a terminal: all three tokens are back.
fn is_back(tag: &str, state: &str, signals: &[i32]) {
    let (path, _holder, _rm) = fifo(&format!("census-{tag}"), 3);
    kill(&path, state, signals);
    assert_eq!(refill(&path, None).unwrap().idle, 3, "a fifo's tokens, {signals:?}, {state}");
    let Some(mut server) = Server::start(3, &[]) else { return };
    kill(&server.path, state, signals);
    assert_eq!(server.settle(3, 0).0, "abc", "a terminal's tokens, {signals:?}, {state}");
}

/// The workers that wait take the bytes that the end writes back: each goes
/// back once more.
#[test]
fn killed_with_workers_that_wait() {
    for signal in [SIGTERM, SIGINT, SIGHUP] {
        is_back(&signal.to_string(), HELD, &[signal]);
    }
}

/// Also with the signal sent twice, as `timeout` does: to its child, and then
/// to the whole group.
#[test]
fn killed_while_a_worker_has_just_read_a_token() {
    for signals in [&[SIGTERM][..], &[SIGTERM, SIGTERM]] {
        // Not on a terminal: there the tokens come round by way of the server,
        // and nobody knows how long that takes.
        let (path, _holder, _rm) = fifo("census-read", 3);
        kill(&path, JUST_READ, signals);
        assert_eq!(refill(&path, None).unwrap().idle, 3, "{signals:?}");
    }
}

#[test]
fn killed_while_a_token_is_on_its_way_back() {
    is_back("back", ON_ITS_WAY_BACK, &[SIGTERM]);
}

#[test]
fn killed_while_a_compiler_ends() {
    is_back("late", RELEASED_LATE, &[SIGTERM]);
}

/// Nobody can take the tokens back, and the end does not wait for that.
#[test]
fn killed_after_a_hang_up() {
    let Some(mut server) = Server::start(3, &[]) else { return };
    let state = format!("{HELD}print('up', flush=True)\nsys.stdin.readline()\n");
    let mut script = census_client(&server.path, &format!("{KILLED}{state}{WAIT}"));
    let mut out = BufReader::new(script.stdout.take().unwrap());
    let mut text = String::new();
    out.read_line(&mut text).unwrap();
    server.hang_up();
    writeln!(script.stdin.as_mut().unwrap()).unwrap();
    out.read_line(&mut text).unwrap();
    send(script.id(), SIGTERM);
    let end = script.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&end.stderr);
    assert_eq!((text.as_str(), end.status.code()), ("up\nready\n", Some(1)), "{stderr}");
    assert!(stderr.matches("the job server is gone").count() <= 1, "{stderr}");
    assert!(!stderr.contains("Traceback"), "{stderr}");
}

/// A write that blocks does not keep the process: SIGALRM ends it.
#[test]
fn killed_while_nobody_takes_its_tokens() {
    let (path, _holder, _rm) = fifo("census-full", 3);
    let mut script = census_client(&path, &format!("{KILLED}js.LIMIT = 1\n{WAIT}"));
    let mut out = BufReader::new(script.stdout.take().unwrap());
    let mut text = String::new();
    out.read_line(&mut text).unwrap();
    let _full = super::tests::fill(&path);
    send(script.id(), SIGTERM);
    wait_until("the end", || script.try_wait().unwrap().is_some());
    assert_eq!(script.wait().unwrap().signal(), Some(SIGALRM));
}

/// Under `nohup` the run goes on after SIGHUP.
#[test]
fn a_census_under_nohup_goes_on_after_sighup() {
    let (path, _holder, _rm) = fifo("census-nohup", 3);
    let code = format!("{KILLED}{HELD}{WAIT}");
    let mut script = census_command("nohup", &path, &code).spawn().unwrap();
    let mut out = BufReader::new(script.stdout.take().unwrap());
    let mut text = String::new();
    out.read_line(&mut text).unwrap();
    send(script.id(), SIGHUP);
    let _ = writeln!(script.stdin.as_mut().unwrap());
    out.read_line(&mut text).unwrap();
    assert_eq!(text, "ready\ngoes on\n");
    send(script.id(), SIGTERM);
    assert_eq!(script.wait().unwrap().code(), Some(1));
    assert_eq!(refill(&path, None).unwrap().idle, 3);
}
