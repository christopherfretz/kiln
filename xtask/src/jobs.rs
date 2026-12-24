//! GNU make jobserver client (the `fifo:<path>` style), so the processes
//! xtask spawns share one host-wide parallelism pool with cargo and rustc
//! (`spec/harness.md` "Jobserver").
//!
//! When `MAKEFLAGS` carries `--jobserver-auth=fifo:<path>` (make 4.4's fifo
//! style; `scripts/env.sh` exports it when the shared pool is live), the path
//! is a fifo, or the terminal device of a managed job server, which tells
//! taken tokens from returned ones that way ([`Channel`]). Either way every
//! child started through [`crate::util::process`] holds a [`Token`] for its
//! lifetime. Like make, the process owns one *implicit* token: one child may
//! run without taking anything from the pool, every further concurrent child
//! reads one byte from the path and writes the same byte back when it exits.
//! `-j N` stays the number of worker threads, so it is an upper bound on
//! in-flight children; the pool can only lower it. Without a jobserver (no
//! `MAKEFLAGS`, the older `--jobserver-fds=R,W` form, which needs inherited
//! descriptors, or a path that cannot be used) [`Client::acquire`] is free
//! and `-j` alone bounds the parallelism, exactly as before. A job server that
//! fails later (a terminal that its server has closed) leaves the implicit
//! token only: one child at a time, never `-j`.
//!
//! Waiting is done by one lazily started helper thread blocked in `read` on
//! the path, never by the workers themselves: a worker blocked in `read`
//! could not notice that the implicit token became free in the meantime.
//! Tokens are released by `Drop`, so a panicking worker, a child killed by
//! the memory cap or the timeout, and an early `?` return all give the token
//! back, and [`finish`] makes sure that the helper keeps none when the process
//! ends. SIGINT, SIGTERM and SIGHUP (unless it was ignored at the start, as
//! under `nohup`) are caught (by a `signal-hook` thread, so the
//! `unsafe` of signal handling stays in that dependency): every live child of
//! `util::process` is killed and reaped, then the held and spare pool bytes
//! are written back, then the signal's default action ends the process,
//! always, within a bound, whatever the cleanup or the other threads do
//! ([`release_on_signal`]). Only SIGKILL (which no process can catch) or another uncaught
//! fatal signal loses the tokens xtask held, as it would for make or cargo;
//! `cargo xtask jobserver refill` restores the pool afterwards.

use std::fs::{File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The jobserver this process inherited, if any (read from `MAKEFLAGS` once).
/// The first call also starts the signal thread (with or without a
/// pool: it kills the live children either way).
pub fn global() -> &'static Client {
    static SIGNALS: Once = Once::new();
    let client = GLOBAL.get_or_init(|| {
        let flags = std::env::var("MAKEFLAGS").unwrap_or_default();
        let Some(path) = path_from_makeflags(&flags) else { return Client::none() };
        Client::open(&path).unwrap_or_else(|e| {
            eprintln!(
                "xtask: warning: cannot use job server {} ({e}); falling back to -j",
                path.display()
            );
            Client::none()
        })
    });
    SIGNALS.call_once(|| {
        hold_panics_while_interrupted();
        release_on_signal(client);
    });
    client
}

/// What [`global`] returns once it has been called.
static GLOBAL: OnceLock<Client> = OnceLock::new();

/// Whether the signal thread runs (set once it is started).
static SIGNALS_CAUGHT: AtomicBool = AtomicBool::new(false);

/// Starts the signal thread if it is not running yet ([`global`])
/// and says whether it runs: when it does, a child in a process group of
/// its own is still stopped by an interrupt of xtask
/// (`util::process::run_step`).
pub fn signals_caught() -> bool {
    global();
    SIGNALS_CAUGHT.load(Ordering::SeqCst)
}

/// The signal that interrupted the process (0: none yet), set by the signal
/// thread before anything else happens on the signal path.
static INTERRUPTED: AtomicI32 = AtomicI32::new(0);

/// The interrupting signal, once a signal that is caught has arrived.
pub fn interrupted() -> Option<i32> {
    match INTERRUPTED.load(Ordering::SeqCst) {
        0 => None,
        s => Some(s),
    }
}

/// The time limits of the signal path (`spec/harness.md` "Jobserver",
/// Signals). The test binary can stretch or shrink them through
/// `KILN_XTASK_TEST_SIGNAL_MS=<reap>,<term>,<bound>` (milliseconds), so the
/// tests can hold a phase open without sleeping; release builds never read it.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// How long the cleanup waits for its killed children to be reaped
    /// before returning the tokens anyway (a child in uninterruptible sleep).
    reap: Duration,
    /// How long a cargo step gets after `SIGTERM` before `SIGKILL`.
    term: Duration,
    /// How long the whole cleanup may take before the process ends anyway
    /// (a cleanup blocked on a full stderr pipe, a lock, a stuck child).
    bound: Duration,
}

fn limits() -> Limits {
    let default = Limits {
        reap: Duration::from_secs(10),
        term: crate::util::process::TERM_GRACE,
        bound: Duration::from_secs(15),
    };
    #[cfg(test)]
    if let Ok(v) = std::env::var("KILN_XTASK_TEST_SIGNAL_MS") {
        let ms: Vec<u64> = v.split(',').filter_map(|s| s.parse().ok()).collect();
        if let [reap, term, bound] = ms[..] {
            return Limits {
                reap: Duration::from_millis(reap),
                term: Duration::from_millis(term),
                bound: Duration::from_millis(bound),
            };
        }
    }
    default
}

/// A signal this soon after the first is the same interruption delivered
/// twice (`timeout(1)` signals its child and then its whole process group),
/// not a second request.
const DUPLICATE_WINDOW: Duration = Duration::from_millis(500);

/// The signals that end xtask through the cleanup. A shell or `nohup` that
/// lets a command outlive its terminal starts it with SIGHUP ignored; that has
/// to stay so, and a handler would undo it. `std` cannot ask for the disposition
/// (`sigaction` is `unsafe`), but Linux tells it in `/proc/self/status`. Where
/// nothing tells it, SIGHUP keeps its disposition: by default it ends xtask at
/// once, and the tokens are lost.
#[cfg(unix)]
fn caught_signals(status: Option<&str>) -> Vec<i32> {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    let mut signals = vec![SIGINT, SIGTERM];
    if status.and_then(|s| ignores(s, SIGHUP)) == Some(false) {
        signals.push(SIGHUP);
    }
    signals
}

/// Whether the process with this `/proc/<pid>/status` ignores `signal`:
/// `SigIgn` is a hexadecimal mask whose lowest bit is signal 1.
#[cfg(unix)]
fn ignores(status: &str, signal: i32) -> Option<bool> {
    let mask = status.lines().find_map(|l| l.strip_prefix("SigIgn:"))?;
    let mask = u64::from_str_radix(mask.trim(), 16).ok()?;
    Some(mask >> (signal - 1) & 1 == 1)
}

/// Starts the signal thread (`spec/harness.md` "Jobserver", Signals). On the
/// first of [`caught_signals`] it records the signal and starts the cleanup on
/// a thread of its own: kill and reap every live child
/// (`util::process::kill_live_children`), then return every pool byte the
/// process holds (after the children are dead, so the pool is never
/// oversubscribed by an orphan, and exactly once), then report both on
/// stderr. Whatever the cleanup does (finishes, panics, blocks on a full
/// stderr pipe or a stuck child), the signal thread ends the process with
/// the signal's default action once it is over or after [`Limits::bound`]
/// (exit status 128 + signal if that cannot be emulated). A second signal
/// during the cleanup ends the process at once, after `SIGKILL` to every live
/// child group. Nothing on this thread can panic: its messages ignore write
/// errors (stderr may be a pipe whose reader is gone, which is how WP-1436's
/// hang happened: the message panicked, the thread died, and the main thread
/// waited for it forever).
#[cfg(unix)]
fn release_on_signal(client: &'static Client) {
    let caught = caught_signals(std::fs::read_to_string("/proc/self/status").ok().as_deref());
    let mut signals = match signal_hook::iterator::Signals::new(caught) {
        Ok(s) => s,
        Err(e) => {
            say(format_args!(
                "xtask: warning: cannot catch signals ({e}); an interrupted run \
                 will neither kill its children nor return its jobserver tokens"
            ));
            return;
        }
    };
    let spawned = std::thread::Builder::new().name(SIGNAL_THREAD.into()).spawn(move || {
        // `forever` only ends when the handle is closed, which nothing does.
        let Some(sig) = signals.forever().next() else { return };
        INTERRUPTED.store(sig, Ordering::SeqCst);
        let limits = limits();
        let start = Instant::now();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let cleanup = move || {
            let killed = crate::util::process::kill_live_children(limits.reap, limits.term);
            let returned = client.release_all();
            if killed > 0 {
                say(format_args!("xtask: signal {sig}: killed {killed} child process(es)"));
            }
            if returned > 0 {
                say(format_args!("xtask: signal {sig}: returned {returned} jobserver token(s)"));
            }
            let _ = tx.send(());
        };
        let worker = std::thread::Builder::new().name(CLEANUP_THREAD.into());
        if let Err(e) = worker.spawn(cleanup) {
            // No thread for it: the cleanup runs here, unbounded but
            // panic-free; the main thread's own deadline still holds.
            let _ = crate::util::process::kill_live_children(limits.reap, limits.term);
            client.release_all();
            say_bounded(format!("xtask: warning: cannot start the cleanup thread ({e})"));
            die(sig);
        }
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                // Done, or the cleanup panicked (its sender is gone).
                Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
            if start.elapsed() >= limits.bound {
                crate::util::process::kill_live_children_now();
                client.release_all();
                say_bounded(format!(
                    "xtask: signal {sig}: cleanup still running after {:.1}s; exiting anyway",
                    limits.bound.as_secs_f64()
                ));
                break;
            }
            if let Some(again) = signals.pending().next()
                && start.elapsed() >= DUPLICATE_WINDOW
            {
                crate::util::process::kill_live_children_now();
                client.release_all();
                say_bounded(format!("xtask: signal {again}: exiting without waiting for cleanup"));
                die(again);
            }
        }
        die(sig);
    });
    match spawned {
        Ok(_) => SIGNALS_CAUGHT.store(true, Ordering::SeqCst),
        Err(e) => {
            say(format_args!("xtask: warning: cannot start the jobserver signal thread ({e})"));
        }
    }
}

#[cfg(not(unix))]
fn release_on_signal(_: &'static Client) {}

/// The names of the threads of the signal path.
const SIGNAL_THREAD: &str = "jobserver-signals";
const CLEANUP_THREAD: &str = "jobserver-cleanup";

/// One line on stderr that never panics: on the signal path stderr may be a
/// pipe whose reader is gone (EPIPE), where `eprintln!` panics.
fn say(args: std::fmt::Arguments<'_>) {
    let _ = writeln!(std::io::stderr(), "{args}");
}

/// Prints what [`State::failed`] returned. Not with the pool's lock held.
fn say_warning(warning: Option<String>) {
    if let Some(line) = warning {
        say(format_args!("{line}"));
    }
}

/// [`say`] on a thread of its own, waiting for it at most 100 ms: the
/// signal thread must not block on a full stderr pipe.
fn say_bounded(line: String) {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().spawn(move || {
        say(format_args!("{line}"));
        let _ = tx.send(());
    });
    if spawned.is_ok() {
        let _ = rx.recv_timeout(Duration::from_millis(100));
    }
}

/// Ends the process as `sig` would by default (so the parent sees "killed
/// by SIGTERM"); if that does not end it, `_exit(128 + sig)` without running
/// exit handlers, which `std::process::exit` would do and which can block
/// behind another thread's exit.
#[cfg(unix)]
fn die(sig: i32) -> ! {
    let _ = signal_hook::low_level::emulate_default_handler(sig);
    signal_hook::low_level::exit(128 + sig)
}

#[cfg(not(unix))]
fn die(sig: i32) -> ! {
    std::process::exit(128 + sig)
}

/// For a thread that finds the process interrupted ([`interrupted`]): waits
/// for the signal thread to end the process, and ends it itself if that has
/// not happened well after [`Limits::bound`], so no thread is left waiting
/// forever. The cargo steps of `util::process::run_step`, `main` once a
/// command returns, and a thread panicking during the cleanup (its panic
/// message would mostly be the dead stderr pipe) end here.
pub fn exit_interrupted() -> ! {
    let deadline = Instant::now() + limits().bound + Duration::from_secs(5);
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        std::thread::park_timeout(deadline - now);
    }
    die(interrupted().unwrap_or(15))
}

/// Runs `main`'s command and gives every token back when it is over, also
/// when it panics: no token is held then, but the helper may have a read
/// open that a worker no longer needed (it got the implicit token instead),
/// and a byte that read takes would end with the process. The exit code is
/// the command's, unless the process is being interrupted, also while this
/// waits: then the signal thread ends it (with the signal's status, after the
/// cleanup) instead of `main` racing it to `exit`, or a panic to 101.
pub fn finish(command: impl FnOnce() -> ExitCode) -> ExitCode {
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            // Once interrupted, the tokens are the cleanup's to return: only
            // it knows when the children they belong to are dead.
            if interrupted().is_none()
                && let Some(client) = GLOBAL.get()
            {
                client.release_all();
            }
            if interrupted().is_some() {
                exit_interrupted();
            }
        }
    }
    let _release = Release;
    command()
}

/// Makes a panic of any other thread during the cleanup wait for the
/// process to end ([`exit_interrupted`]) instead of unwinding into `main`,
/// which would exit with 101 before the children are reaped and the tokens
/// returned. Outside an interruption the previous hook runs as before.
fn hold_panics_while_interrupted() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let own = std::thread::current()
            .name()
            .is_some_and(|n| n == SIGNAL_THREAD || n == CLEANUP_THREAD);
        if interrupted().is_some() && !own {
            exit_interrupted();
        }
        previous(info);
    }));
}

/// The path of the last `--jobserver-auth=` word of `MAKEFLAGS` when it is
/// the `fifo:<path>` form (make passes the last one as authoritative). The
/// form says `fifo:` for a terminal device too.
pub fn path_from_makeflags(flags: &str) -> Option<PathBuf> {
    flags
        .split_ascii_whitespace()
        .filter_map(|w| w.strip_prefix("--jobserver-auth="))
        .next_back()?
        .strip_prefix("fifo:")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

/// A jobserver connection, or the "no jobserver" stand-in.
#[derive(Debug)]
pub struct Client {
    pool: Option<Arc<Pool>>,
}

#[derive(Debug)]
struct Pool {
    path: PathBuf,
    channel: Channel,
    /// Where tokens are given back.
    file: File,
    /// Where the helper takes them: another descriptor, so that
    /// [`Pool::waits_for_a_byte`] can tell its `read` from any other call.
    reader: File,
    settle: Settle,
    state: Mutex<State>,
    /// Workers waiting for a token.
    workers: Condvar,
    /// The helper waiting for a read request.
    helper: Condvar,
}

// Four independent flags of one mutex-guarded state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug)]
struct State {
    implicit_free: bool,
    /// Pool bytes read for (or handed over to) waiting workers.
    spare: Vec<u8>,
    waiters: usize,
    /// Reads the helper still has to do (including one in flight).
    requested: usize,
    helper_started: bool,
    /// The helper's `/proc` directory, where there is one.
    helper_proc: Option<PathBuf>,
    /// The job server failed: only the implicit token is left, so one child
    /// runs at a time.
    broken: bool,
    /// Pool bytes held by live [`Token`]s (returned by
    /// [`Client::release_all`] if the process is interrupted).
    held: Vec<u8>,
    /// [`Client::release_all`] ran: every byte went back, so tokens dropped
    /// later return nothing and new ones are free (the process is exiting).
    released: bool,
    /// When it had written them all.
    given_back: Option<Instant>,
    /// The helper is in (or just back from) a `read` of the path, so it may
    /// hold a byte nobody has accounted for yet.
    reading: bool,
}

impl State {
    /// The job server failed, as `why` says: the waiting workers take turns
    /// with the implicit token from now on, each when that comes free, so
    /// nobody is woken here. The first failure returns the
    /// warning, which the caller prints once the lock is released
    /// ([`say_warning`]): a message that blocks must hold up nobody.
    #[must_use]
    fn failed(&mut self, why: &str) -> Option<String> {
        if std::mem::replace(&mut self.broken, true) {
            return None;
        }
        Some(format!(
            "xtask: warning: {why}; going on with the implicit token only, one child at a time"
        ))
    }
}

/// A held parallelism slot; dropping it releases it.
#[derive(Debug)]
pub struct Token {
    kind: Kind,
    pool: Option<Arc<Pool>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// No jobserver (or a broken one): nothing to give back.
    Free,
    Implicit,
    Pool(u8),
}

impl Client {
    /// No jobserver: [`Client::acquire`] never waits.
    pub fn none() -> Self {
        Self { pool: None }
    }

    /// Connects to the job server at `path` (opened read+write, so neither
    /// end of a fifo ever sees EOF or EPIPE). Anything but a fifo or a
    /// terminal device in raw mode is refused.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        Self::open_with(path, SETTLE)
    }

    fn open_with(path: &Path, settle: Settle) -> std::io::Result<Self> {
        let channel = Channel::of(path)?;
        let file = match channel {
            Channel::Fifo => OpenOptions::new().read(true).write(true).open(path)?,
            Channel::Terminal => open_terminal(path)?,
        };
        let reader = file.try_clone()?;
        let state = State {
            implicit_free: true,
            spare: Vec::new(),
            waiters: 0,
            requested: 0,
            helper_started: false,
            helper_proc: None,
            broken: false,
            held: Vec::new(),
            released: false,
            given_back: None,
            reading: false,
        };
        Ok(Self {
            pool: Some(Arc::new(Pool {
                path: path.to_owned(),
                channel,
                file,
                reader,
                settle,
                state: Mutex::new(state),
                workers: Condvar::new(),
                helper: Condvar::new(),
            })),
        })
    }

    /// `fifo:<path>` or `terminal:<path>`, or `None` without a jobserver.
    pub fn describe(&self) -> Option<String> {
        self.pool.as_ref().map(|p| {
            let form = match p.channel {
                Channel::Fifo => "fifo",
                Channel::Terminal => "terminal",
            };
            format!("{form}:{}", p.path.display())
        })
    }

    /// Blocks until a slot is available: the implicit token if it is free,
    /// else one byte from the pool. Without a jobserver it returns at once.
    pub fn acquire(&self) -> Token {
        let Some(pool) = &self.pool else { return Token { kind: Kind::Free, pool: None } };
        let token = |kind| Token { kind, pool: Some(Arc::clone(pool)) };
        let mut st = pool.lock();
        if st.implicit_free {
            st.implicit_free = false;
            return token(Kind::Implicit);
        }
        if st.released {
            return token(Kind::Free);
        }
        st.waiters += 1;
        if !st.broken {
            st.requested += 1;
            if !std::mem::replace(&mut st.helper_started, true) {
                let p = Arc::clone(pool);
                let spawned =
                    std::thread::Builder::new().name("jobserver".into()).spawn(move || helper(&p));
                if let Err(e) = spawned {
                    let warning = st.failed(&format!("cannot start jobserver helper ({e})"));
                    drop(st);
                    say_warning(warning);
                    st = pool.lock();
                }
            }
            pool.helper.notify_one();
        }
        loop {
            // A spare byte was read (or handed over) for a waiter: take it
            // before the implicit token, otherwise it would be stranded in
            // `spare` with nobody waiting for it — a pool token this process
            // keeps but does not use, and leaks on a normal exit.
            if let Some(b) = st.spare.pop() {
                st.waiters -= 1;
                st.held.push(b);
                return token(Kind::Pool(b));
            }
            if st.implicit_free {
                st.implicit_free = false;
                st.waiters -= 1;
                // The read requested for us is no longer needed.
                st.requested = st.requested.saturating_sub(1);
                return token(Kind::Implicit);
            }
            if st.released {
                st.waiters -= 1;
                return token(Kind::Free);
            }
            st = pool.workers.wait(st).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Writes every pool byte this process holds (by live tokens, or read
    /// for waiting workers) back to the job server, and returns how many it
    /// took. After it, dropping a token returns nothing and acquiring is free: it
    /// is the last act of a process, interrupted or not. Idempotent.
    pub fn release_all(&self) -> usize {
        let Some(pool) = &self.pool else { return 0 };
        let bytes: Vec<u8> = {
            let mut st = pool.lock();
            st.released = true;
            let mut v = std::mem::take(&mut st.held);
            v.append(&mut st.spare);
            v
        };
        pool.workers.notify_all();
        let mut returned = 0;
        for &b in &bytes {
            match pool.give_back(b) {
                Ok(()) => returned += 1,
                Err(e) => {
                    let warning = pool.write_failed(&mut pool.lock(), &e);
                    if let Some(line) = warning {
                        // The signal thread comes here too: it must not block.
                        say_bounded(line);
                    }
                }
            }
        }
        // From here on the helper begins no `read`. It may be in one, for a
        // worker that no longer needs it, and take a byte: one just written
        // back, or another client's. That byte goes straight back too, but
        // only if the process lives that long, so an open read is waited for.
        // The time counts from here, once per process, also where the helper
        // looks asleep: that look is not proof (`waits_in_read`).
        let mut st = pool.lock();
        let given_back = *st.given_back.get_or_insert_with(Instant::now);
        while st.reading {
            if given_back.elapsed() >= pool.settle.limit(pool.waits_for_a_byte(&st)) {
                break;
            }
            let wait = Duration::from_millis(1);
            st = pool.workers.wait_timeout(st, wait).unwrap_or_else(PoisonError::into_inner).0;
        }
        returned
    }
}

impl Pool {
    /// The state is a handful of counters updated atomically under the lock,
    /// so a poisoned lock still holds a consistent value.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns `byte` to the shared pool. A terminal whose server is gone
    /// gives EIO; the caller reports it ([`Pool::write_failed`]).
    fn give_back(&self, byte: u8) -> std::io::Result<()> {
        (&self.file).write_all(&[byte])
    }

    #[must_use]
    fn write_failed(&self, st: &mut State, e: &std::io::Error) -> Option<String> {
        let path = self.path.display();
        st.failed(&format!("lost a jobserver token: write to {path} failed ({e})"))
    }

    /// Waits for one token from the job server. The read blocks: with looks
    /// now and then, every token would go to the clients that wait in a
    /// `read` (on a terminal device a look even fails while one of them
    /// sleeps in it).
    fn read_token(&self) -> std::io::Result<u8> {
        let mut byte = [0u8; 1];
        (&self.reader).read_exact(&mut byte)?;
        #[cfg(test)]
        tests::hold_a_read_token(self);
        Ok(byte[0])
    }

    /// Whether the helper waits in its `read` and has no byte; `None` where
    /// the system does not say.
    #[cfg(target_os = "linux")]
    fn waits_for_a_byte(&self, st: &State) -> Option<bool> {
        use std::os::fd::AsRawFd as _;
        let dir = st.helper_proc.as_ref()?;
        // In this order: the helper cannot go back into the read while `st` is
        // locked, so one that is in it now was in it when `stat` was read.
        let stat = std::fs::read_to_string(dir.join("stat")).ok()?;
        let call = std::fs::read_to_string(dir.join("syscall")).ok()?;
        Some(waits_in_read(&stat, &call, self.reader.as_raw_fd()))
    }

    #[cfg(not(target_os = "linux"))]
    #[allow(clippy::unused_self)]
    fn waits_for_a_byte(&self, _: &State) -> Option<bool> {
        None
    }
}

/// Whether a thread with these `/proc` files, `stat` and `syscall`, seems to
/// wait in `read(descriptor, ..)` for a byte to come. `syscall` names the call
/// that a sleeping thread is in (`<number> <descriptor> <buffer> ..`) and says
/// `running` for one that has been woken. A reader that has taken its byte
/// can sleep once more before `read` returns: on ext4 it may have to write the
/// fifo's access time. Such a sleep should be uninterruptible (`D`), and the
/// wait for a byte, or for one's turn behind another reader of a terminal, is
/// interruptible (`S`), so the state counts too.
///
/// Nobody has measured that `D`; `xtask/fixtures/fifo-reader-state.c` looks
/// for it. Should such a reader show `S`, [`Client::release_all`] still waits
/// [`Settle::asleep`] for it, and its token is lost only if the file system
/// holds it up for longer than that.
#[cfg(target_os = "linux")]
fn waits_in_read(stat: &str, call: &str, descriptor: i32) -> bool {
    // The state follows the thread's name, which is in parentheses.
    let state = stat.rsplit_once(')').and_then(|(_, rest)| rest.split_ascii_whitespace().next());
    state == Some("S")
        && call.split_ascii_whitespace().nth(1) == Some(format!("{descriptor:#x}").as_str())
}

/// How long [`Client::release_all`] waits for a helper `read` that is open.
#[derive(Clone, Copy, Debug)]
struct Settle {
    /// While the helper is seen awake, or held up with its byte.
    awake: Duration,
    /// While the system does not say what the helper does.
    unknown: Duration,
    /// While it looks asleep ([`waits_in_read`]). It may have a byte after
    /// all, and a token just given back may still reach it: the server of a
    /// terminal device gives it out again.
    asleep: Duration,
}

impl Settle {
    /// By what [`Pool::waits_for_a_byte`] says.
    fn limit(&self, waits_for_a_byte: Option<bool>) -> Duration {
        match waits_for_a_byte {
            Some(true) => self.asleep,
            Some(false) => self.awake,
            None => self.unknown,
        }
    }
}

const SETTLE: Settle = Settle {
    awake: Duration::from_secs(2),
    unknown: Duration::from_millis(200),
    asleep: Duration::from_millis(50),
};

/// Reads one pool byte per request; a byte nobody waits for any more goes
/// straight back to the pool. After [`Client::release_all`] it reads no more.
fn helper(pool: &Pool) {
    let own_proc = std::fs::read_link("/proc/thread-self").ok().map(|p| Path::new("/proc").join(p));
    pool.lock().helper_proc = own_proc;
    loop {
        {
            let mut st = pool.lock();
            while st.requested == 0 || st.released {
                st = pool.helper.wait(st).unwrap_or_else(PoisonError::into_inner);
            }
            st.reading = true;
        }
        let r = pool.read_token();
        let mut st = pool.lock();
        st.reading = false;
        st.requested = st.requested.saturating_sub(1);
        match r {
            Ok(byte) if st.waiters > st.spare.len() && !st.released => {
                st.spare.push(byte);
                pool.workers.notify_all();
            }
            Ok(byte) => {
                // Under the lock, so `release_all` sees `reading` clear only
                // once the byte is back.
                let written = pool.give_back(byte);
                let warning = written.err().and_then(|e| pool.write_failed(&mut st, &e));
                pool.workers.notify_all();
                drop(st);
                say_warning(warning);
            }
            Err(e) => {
                // A terminal whose server has closed it reads as ended, or
                // fails (EIO) if the read was waiting; a fifo open read+write
                // never ends.
                let why = if e.kind() == std::io::ErrorKind::UnexpectedEof {
                    "the job server closed it".to_owned()
                } else {
                    e.to_string()
                };
                let path = pool.path.display();
                let warning = st.failed(&format!("jobserver read from {path} failed ({why})"));
                drop(st);
                say_warning(warning);
                return;
            }
        }
    }
}

/// What a `--jobserver-auth=fifo:<path>` path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channel {
    /// One pool that every client reads from and writes to.
    Fifo,
    /// A terminal device handed out by a managed job server: what a client
    /// writes back reaches the server and no other client, so the server
    /// alone puts tokens in.
    Terminal,
}

impl Channel {
    /// The form of `path`, from its file type alone (nothing is opened). The
    /// error names the type found.
    #[cfg(unix)]
    fn of(path: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::FileTypeExt as _;
        let t = std::fs::metadata(path)?.file_type();
        let found = if t.is_fifo() {
            return Ok(Self::Fifo);
        } else if t.is_char_device() {
            return Ok(Self::Terminal);
        } else if t.is_file() {
            "a regular file"
        } else if t.is_dir() {
            "a directory"
        } else if t.is_socket() {
            "a socket"
        } else {
            "a block device"
        };
        Err(std::io::Error::other(format!("{found}, not a fifo or a terminal device")))
    }

    #[cfg(not(unix))]
    fn of(_: &Path) -> std::io::Result<Self> {
        Ok(Self::Fifo)
    }
}

/// Opens a managed job server's terminal device: read+write, blocking, and
/// with `O_NOCTTY`, so that an xtask that leads a session does not get it as
/// its controlling terminal (it would be stopped or hung up on through it).
/// Refused unless it is a terminal in raw mode ([`not_raw`]).
fn open_terminal(path: &Path) -> std::io::Result<File> {
    use std::io::IsTerminal as _;
    let Some((_, no_ctty)) = OPEN_FLAGS else {
        return Err(std::io::Error::other("a terminal device is not supported on this platform"));
    };
    let mut opts = OpenOptions::new();
    opts.read(true).write(true);
    custom_flags(&mut opts, no_ctty);
    let file = opts.open(path)?;
    if !file.is_terminal() {
        return Err(std::io::Error::other("a character device, not a fifo or a terminal device"));
    }
    // The terminal modes are behind `tcgetattr`, which `std` does not have
    // and xtask, `forbid(unsafe_code)`, cannot call: `stty` prints those of
    // its standard input, which is this very descriptor.
    let out = std::process::Command::new("stty")
        .arg("-a")
        .env("LC_ALL", "C")
        .stdin(file.try_clone()?)
        .output()
        .map_err(|e| std::io::Error::other(format!("cannot check its mode with `stty`: {e}")))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(std::io::Error::other(format!("`stty` cannot read its mode: {}", why.trim())));
    }
    match not_raw(&String::from_utf8_lossy(&out.stdout)) {
        None => Ok(file),
        Some(setting) => Err(std::io::Error::other(format!(
            "a terminal device that is not in raw mode (no `{setting}`), so not a job server's"
        ))),
    }
}

/// The first setting of raw mode that `stty -a`'s output lacks. In any other
/// mode the token discipline breaks: with echo, a byte written back can be
/// read again besides reaching the server (a token out of nothing); in line
/// mode a token is not readable before a newline; with `min` 0 a read ends
/// without a byte; and the translations change a byte, double it (`parmrk`,
/// 0xff) or make it a signal.
fn not_raw(stty: &str) -> Option<&'static str> {
    const FLAGS: [&str; 12] = [
        "-echo", "-echonl", "-icanon", "-isig", "-iexten", "-istrip", "-inlcr", "-igncr", "-icrnl",
        "-ixon", "-parmrk", "-opost",
    ];
    const VALUES: [&str; 2] = ["min = 1", "time = 0"];
    let words: Vec<&str> = stty.split_ascii_whitespace().collect();
    let entries: Vec<&str> = stty.split([';', '\n']).map(str::trim).collect();
    let flag = FLAGS.into_iter().find(|f| !words.contains(f));
    flag.or_else(|| VALUES.into_iter().find(|v| !entries.contains(v)))
}

impl Drop for Token {
    fn drop(&mut self) {
        let Some(pool) = &self.pool else { return };
        match self.kind {
            Kind::Free => {}
            Kind::Implicit => {
                pool.lock().implicit_free = true;
                pool.workers.notify_all();
            }
            Kind::Pool(b) => {
                let mut st = pool.lock();
                if st.released {
                    // `release_all` already wrote this byte back.
                    return;
                }
                if let Some(i) = st.held.iter().position(|&h| h == b) {
                    st.held.swap_remove(i);
                }
                if st.waiters > st.spare.len() && !st.broken {
                    // Hand it to a waiting worker directly; its read request
                    // is then satisfied.
                    st.spare.push(b);
                    st.requested = st.requested.saturating_sub(1);
                    pool.workers.notify_all();
                } else {
                    // Under the lock: a process that ends meanwhile finds the
                    // byte in `held` or back, never on its way.
                    let written = pool.give_back(b);
                    let warning = written.err().and_then(|e| pool.write_failed(&mut st, &e));
                    drop(st);
                    say_warning(warning);
                }
            }
        }
    }
}

// ----- `cargo xtask jobserver` ---------------------------------------------

const JOBSERVER_USAGE: &str = "\
usage: cargo xtask jobserver <status|refill> [--fifo <path>] [--jobs <n>]

  status   print the idle tokens in the pool (read without blocking and put
           straight back). The terminal device of a managed job server is
           only named: its tokens are the server's to count
  refill   top the pool up to <n> idle tokens: count them with non-blocking
           reads, write them back plus the missing ones with non-blocking
           writes. Only meaningful while no client holds tokens (no build or
           test running): tokens in use come back on top. A pool above <n>
           is reported and left alone. Refused on a terminal device: a
           managed job server refills its pool itself

  --fifo <path>  the job server's path; default: MAKEFLAGS'
                 --jobserver-auth=fifo:, else $KILN_JOBSERVER_FIFO, else
                 /run/kiln/jobserver.fifo
  --jobs <n>     the pool size; default $KILN_JOBS, else 20
";

/// `cargo xtask jobserver status|refill` (`spec/harness.md` "Jobserver").
pub fn main(args: impl IntoIterator<Item = String>) -> ExitCode {
    match jobserver_cmd(args) {
        Ok(Some(line)) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Ok(None) => {
            print!("{JOBSERVER_USAGE}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("xtask jobserver: {e}\n\n{JOBSERVER_USAGE}");
            ExitCode::from(2)
        }
    }
}

fn jobserver_cmd(args: impl IntoIterator<Item = String>) -> Result<Option<String>, String> {
    let mut cmd = None;
    let mut fifo = None;
    let mut jobs = None;
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            inline.clone().or_else(|| it.next()).ok_or_else(|| format!("`{name}` requires a value"))
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(None),
            "--fifo" => fifo = Some(PathBuf::from(value("--fifo")?)),
            "--jobs" => {
                let v = value("--jobs")?;
                jobs = Some(v.parse::<usize>().map_err(|_| format!("bad --jobs `{v}`"))?);
            }
            "status" | "refill" if cmd.is_none() => cmd = Some(flag),
            f => return Err(format!("unknown argument `{f}`")),
        }
    }
    let Some(cmd) = cmd else { return Err("missing command (status or refill)".into()) };
    let fifo = fifo.unwrap_or_else(default_fifo);
    let jobs = match jobs {
        Some(n) => n,
        None => match std::env::var("KILN_JOBS") {
            Ok(v) => v.parse().map_err(|_| format!("bad KILN_JOBS `{v}`"))?,
            Err(_) => DEFAULT_POOL,
        },
    };
    let target = if cmd == "refill" { Some(jobs) } else { None };
    let failed = |e: std::io::Error| format!("{}: {e}", fifo.display());
    if target.is_none() && Channel::of(&fifo).map_err(failed)? == Channel::Terminal {
        open_terminal(&fifo).map_err(failed)?;
        return Ok(Some(format!(
            "jobserver {}: a terminal device, so a managed job server: ask that server for its \
             tokens (reading them here would take them)",
            fifo.display()
        )));
    }
    let r = refill(&fifo, target).map_err(failed)?;
    let at = fifo.display();
    Ok(Some(match target {
        None => format!("jobserver {at}: {} idle token(s) of {jobs}", r.idle),
        Some(_) if r.added > 0 => {
            format!("jobserver {at}: {} idle, added {}: now {jobs}", r.idle, r.added)
        }
        Some(_) if r.idle > jobs => {
            format!("jobserver {at}: {} idle, above {jobs}; left alone", r.idle)
        }
        Some(_) => format!("jobserver {at}: {} idle; full", r.idle),
    }))
}

/// The pool size of `scripts/jobserver.sh` when `KILN_JOBS` is unset.
const DEFAULT_POOL: usize = 20;

fn default_fifo() -> PathBuf {
    let flags = std::env::var("MAKEFLAGS").unwrap_or_default();
    path_from_makeflags(&flags)
        .or_else(|| std::env::var_os("KILN_JOBSERVER_FIFO").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/run/kiln/jobserver.fifo"))
}

#[derive(Debug, PartialEq, Eq)]
struct Refill {
    /// Idle tokens found.
    idle: usize,
    /// Tokens written on top of the ones put back.
    added: usize,
}

/// `(O_NONBLOCK, O_NOCTTY)` for `OpenOptionsExt::custom_flags` (plain
/// constants; no `libc` dependency for two numbers).
#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    not(any(
        target_arch = "mips",
        target_arch = "mips64",
        target_arch = "sparc",
        target_arch = "sparc64",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    ))
))]
const OPEN_FLAGS: Option<(i32, i32)> = Some((0o4000, 0o400));
#[cfg(any(target_os = "macos", target_os = "ios"))]
const OPEN_FLAGS: Option<(i32, i32)> = Some((0x0004, 0x2_0000));
#[cfg(any(
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
const OPEN_FLAGS: Option<(i32, i32)> = Some((0x0004, 0x8000));
#[cfg(not(any(
    all(
        any(target_os = "linux", target_os = "android"),
        not(any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64",
            target_arch = "powerpc",
            target_arch = "powerpc64"
        ))
    ),
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
)))]
const OPEN_FLAGS: Option<(i32, i32)> = None;

/// `opts.custom_flags(flags)` where there is such a thing.
fn custom_flags(opts: &mut OpenOptions, flags: i32) {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(opts, flags);
    #[cfg(not(unix))]
    let _ = (opts, flags);
}

/// Drains the fifo without blocking, writes the bytes back, and with
/// `Some(target)` adds `+` bytes up to `target` idle tokens. Only for a
/// fifo: the tokens in a terminal device are its server's.
fn refill(path: &Path, target: Option<usize>) -> std::io::Result<Refill> {
    use std::io::ErrorKind;
    if Channel::of(path)? == Channel::Terminal {
        open_terminal(path)?;
        return Err(std::io::Error::other(
            "a terminal device, so a managed job server: tokens are neither read from it nor \
             written into it here, that server refills its pool itself",
        ));
    }
    let Some((flag, _)) = OPEN_FLAGS else {
        return Err(std::io::Error::other("non-blocking open is not supported on this platform"));
    };
    let mut opts = OpenOptions::new();
    opts.read(true).write(true);
    custom_flags(&mut opts, flag);
    let mut f = opts.open(path)?;
    let mut got = Vec::new();
    let mut buf = [0u8; 64];
    loop {
        match f.read(&mut buf) {
            // Opened read+write, so there is always a writer: 0 cannot be
            // EOF, but stop rather than spin.
            Ok(0) => break,
            Ok(n) => got.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => {
                // Put back what was taken before failing.
                let _ = f.write_all(&got);
                return Err(e);
            }
        }
    }
    let idle = got.len();
    let added = target.map_or(0, |t| t.saturating_sub(idle));
    got.resize(idle + added, b'+');
    f.write_all(&got)?;
    Ok(Refill { idle, added })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn parses_makeflags() {
        let f = |s: &str| path_from_makeflags(s);
        assert_eq!(f(""), None);
        assert_eq!(f("-j8"), None);
        assert_eq!(
            f(" -j8 --jobserver-auth=fifo:/run/kiln/jobserver.fifo"),
            Some(PathBuf::from("/run/kiln/jobserver.fifo"))
        );
        assert_eq!(f("--jobserver-auth=fifo:/a --jobserver-auth=fifo:/b"), Some("/b".into()));
        // The descriptor forms need inherited fds: ignored.
        assert_eq!(f("-j --jobserver-auth=3,4"), None);
        assert_eq!(f("--jobserver-fds=3,4 -j"), None);
        assert_eq!(f("--jobserver-auth=fifo:"), None);
    }

    /// The helper of an exit probe (`super::exit_tests`) keeps the byte it has
    /// just read until the end has begun and the test says `go`, so that the
    /// process ends in that window.
    pub(super) fn hold_a_read_token(pool: &Pool) {
        let Some(dir) = std::env::var_os("KILN_XTASK_TEST_HOLD").map(PathBuf::from) else { return };
        HOLDS.store(true, Ordering::SeqCst);
        wait_until("the end of the process", || pool.lock().released);
        std::fs::write(dir.join("releasing"), "").unwrap();
        wait_until("the test's `go`", || dir.join("go").exists());
    }

    static HOLDS: AtomicBool = AtomicBool::new(false);

    /// Whether [`hold_a_read_token`] has begun to.
    pub(super) fn holds_a_read_token() -> bool {
        HOLDS.load(Ordering::SeqCst)
    }

    /// Limits that no load reaches, for tests that judge by the order.
    pub(super) const PATIENT: Settle = Settle {
        awake: Duration::from_secs(60),
        unknown: Duration::from_secs(60),
        asleep: Duration::from_secs(60),
    };

    /// Polls for an event of the test. The limit is for a test that fails.
    pub(super) fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The helper waits in its read: a worker has asked for a token.
    pub(super) fn wait_for_the_helper(c: &Client) {
        let pool = c.pool.as_ref().unwrap();
        wait_until("the helper's read", || {
            let st = pool.lock();
            st.reading && pool.waits_for_a_byte(&st) != Some(false)
        });
    }

    /// A thread of this process sleeps in a `read` or `write` of `descriptor`.
    #[cfg(target_os = "linux")]
    pub(super) fn a_thread_waits_on(descriptor: i32) -> bool {
        std::fs::read_dir("/proc/self/task").unwrap().flatten().any(|t| {
            let file = |f| std::fs::read_to_string(t.path().join(f)).unwrap_or_default();
            waits_in_read(&file("stat"), &file("syscall"), descriptor)
        })
    }

    #[test]
    fn no_jobserver_is_free() {
        let c = Client::none();
        assert_eq!(c.describe(), None);
        let toks: Vec<Token> = (0..16).map(|_| c.acquire()).collect();
        assert!(toks.iter().all(|t| t.kind == Kind::Free));
    }

    /// Removes the test fifo's directory.
    pub(super) struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(super) fn fifo(tag: &str, tokens: usize) -> (PathBuf, File, Cleanup) {
        let dir =
            std::env::temp_dir().join(format!("kiln-xtask-jobs-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fifo");
        let ok = std::process::Command::new("mkfifo").arg(&path).status().unwrap().success();
        assert!(ok, "mkfifo failed");
        // A holder end, like scripts/jobserver.sh, primed with the pool.
        let mut holder = OpenOptions::new().read(true).write(true).open(&path).unwrap();
        holder.write_all(&vec![b'+'; tokens]).unwrap();
        (path, holder, Cleanup(dir))
    }

    /// Idle tokens in the fifo (drained non-destructively via a probe client).
    fn idle(path: &Path, expect: usize) -> usize {
        // Read exactly `expect` bytes with a blocking reader in a thread; if
        // fewer are there it would hang, so bound it with a timeout.
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.to_owned();
        std::thread::spawn(move || {
            let mut f = OpenOptions::new().read(true).write(true).open(&p).unwrap();
            let mut buf = vec![0u8; expect];
            f.read_exact(&mut buf).unwrap();
            f.write_all(&buf).unwrap();
            let _ = tx.send(());
        });
        usize::from(rx.recv_timeout(Duration::from_secs(5)).is_ok()) * expect
    }

    #[test]
    fn rejects_a_non_fifo() {
        let p = std::env::temp_dir().join(format!("kiln-xtask-jobs-plain-{}", std::process::id()));
        std::fs::write(&p, "++").unwrap();
        assert!(Client::open(&p).is_err());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn bounds_concurrency_by_pool_plus_implicit() {
        let (path, _holder, _rm) = fifo("bound", 2);
        let c = Client::open(&path).unwrap();
        assert!(c.describe().unwrap().starts_with("fifo:"));
        let live = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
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
        // Every pool token came back.
        assert_eq!(idle(&path, 2), 2);
    }

    #[test]
    fn implicit_token_frees_a_waiter() {
        // Empty pool: only the implicit token exists.
        let (path, _holder, _rm) = fifo("implicit", 0);
        let c = Client::open(&path).unwrap();
        let first = c.acquire();
        assert_eq!(first.kind, Kind::Implicit);
        std::thread::scope(|s| {
            let h = s.spawn(|| c.acquire().kind);
            wait_for_the_helper(&c);
            drop(first);
            assert_eq!(h.join().unwrap(), Kind::Implicit);
        });
    }

    #[test]
    fn release_all_returns_held_and_spare_bytes() {
        let (path, _holder, _rm) = fifo("release", 2);
        let c = Client::open(&path).unwrap();
        let _implicit = c.acquire();
        let a = c.acquire();
        let b = c.acquire();
        assert!(matches!((a.kind, b.kind), (Kind::Pool(_), Kind::Pool(_))));
        assert_eq!(refill(&path, None).unwrap().idle, 0);
        assert_eq!(c.release_all(), 2);
        assert_eq!(c.release_all(), 0, "idempotent");
        // Dropping the tokens afterwards does not return them twice, and a
        // new acquisition is free.
        drop((a, b));
        assert_eq!(c.acquire().kind, Kind::Free);
        assert_eq!(refill(&path, None).unwrap(), Refill { idle: 2, added: 0 });
    }

    /// A thread that sleeps in `read` may have its byte already; only its
    /// state tells (`waits_in_read`).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_reader_held_up_by_the_file_system_does_not_wait_for_a_byte() {
        let stat = |state: &str| format!("41 (a) b) {state} 1 41 41 0 -1 4194368 0 0\n");
        let call = "0 0x5 0x7f0000000000 0x1 0x0 0x0 0x0 0x7f00 0x7f01\n";
        assert!(waits_in_read(&stat("S"), call, 5));
        assert!(!waits_in_read(&stat("D"), call, 5));
        assert!(!waits_in_read(&stat("R"), "running\n", 5));
        assert!(!waits_in_read(&stat("S"), call, 6), "another file");
        assert!(!waits_in_read("", "", 5));
    }

    /// Fills the fifo, so that a write to it waits.
    #[cfg(target_os = "linux")]
    pub(super) fn fill(path: &Path) -> File {
        let mut opts = OpenOptions::new();
        opts.read(true).write(true);
        custom_flags(&mut opts, OPEN_FLAGS.unwrap().0);
        let mut other = opts.open(path).unwrap();
        while other.write(&[b'+'; 512]).is_ok() {}
        while other.write(b"+").is_ok() {}
        other
    }

    /// Waits until a thread writes a token to the full fifo; whether the
    /// lock is held then. Lets the write go on.
    #[cfg(target_os = "linux")]
    fn locked_during_the_write(pool: &Pool, mut other: File) -> bool {
        use std::os::fd::AsRawFd as _;
        wait_until("the write", || a_thread_waits_on(pool.file.as_raw_fd()));
        let locked = pool.state.try_lock().is_err();
        // A page has to be free before the write goes on.
        other.read_exact(&mut [0; 8192]).unwrap();
        locked
    }

    /// A process that ends while a token is on its way back must not miss it:
    /// it is no longer held, so only the lock tells. The write is made to
    /// wait, by a full fifo.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_token_on_its_way_back_holds_the_lock() {
        let (path, _holder, _rm) = fifo("full", 1);
        let c = Client::open(&path).unwrap();
        let _implicit = c.acquire();
        let token = c.acquire();
        assert_eq!(token.kind, Kind::Pool(b'+'));
        let other = fill(&path);
        let pool = c.pool.as_ref().unwrap();
        std::thread::scope(|s| {
            s.spawn(move || drop(token));
            assert!(locked_during_the_write(pool, other));
        });
    }

    /// The same for the token that the helper read for nobody: `reading` is
    /// clear already.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_token_the_helper_gives_back_holds_the_lock() {
        let (path, _holder, _rm) = fifo("full-helper", 0);
        let c = Client::open(&path).unwrap();
        let implicit = c.acquire();
        std::thread::scope(|s| {
            let worker = s.spawn(|| c.acquire().kind);
            wait_for_the_helper(&c);
            drop(implicit);
            assert_eq!(worker.join().unwrap(), Kind::Implicit);
        });
        let pool = c.pool.as_ref().unwrap();
        // The helper needs the lock before it writes, so the fifo is full by
        // then: the byte it takes frees no page.
        let st = pool.lock();
        let other = fill(&path);
        drop(st);
        assert!(locked_during_the_write(pool, other));
    }

    /// The limits that xtask runs with (`spec/harness.md` "Jobserver", The end
    /// of the process): the other tests bring their own.
    #[test]
    fn the_end_waits_as_long_as_the_spec_says() {
        assert_eq!(SETTLE.limit(Some(false)), Duration::from_secs(2), "awake");
        assert_eq!(SETTLE.limit(Some(true)), Duration::from_millis(50), "looks asleep");
        assert_eq!(SETTLE.limit(None), Duration::from_millis(200), "the system does not say");
        let (path, _holder, _rm) = fifo("settle", 0);
        let used = Client::open(&path).unwrap().pool.unwrap().settle;
        assert_eq!(format!("{used:?}"), format!("{SETTLE:?}"));
    }

    #[test]
    fn a_hang_up_is_caught_unless_it_was_ignored() {
        let status =
            |mask: &str| format!("Name:\txtask\nSigBlk:\t1\nSigIgn:\t{mask}\nSigCgt:\t1\n");
        let caught = |mask: &str| caught_signals(Some(&status(mask)));
        assert_eq!(caught("0000000000000000"), [2, 15, 1]);
        assert_eq!(caught("0000000000001000"), [2, 15, 1], "SIGPIPE is ignored");
        assert_eq!(caught("0000000000000001"), [2, 15]);
        assert_eq!(caught("8000000000001003"), [2, 15]);
        assert_eq!(caught("?"), [2, 15], "not known");
        assert_eq!(caught_signals(None), [2, 15], "no such file");
    }

    #[test]
    fn refill_tops_up_without_blocking() {
        let (path, _holder, _rm) = fifo("refill", 3);
        assert_eq!(refill(&path, None).unwrap(), Refill { idle: 3, added: 0 });
        assert_eq!(refill(&path, Some(5)).unwrap(), Refill { idle: 3, added: 2 });
        assert_eq!(refill(&path, Some(5)).unwrap(), Refill { idle: 5, added: 0 });
        // Above the target: left alone.
        assert_eq!(refill(&path, Some(4)).unwrap(), Refill { idle: 5, added: 0 });
        assert_eq!(refill(&path, None).unwrap().idle, 5);
        // An empty pool is counted, not waited on.
        let (empty, _h, _rm2) = fifo("refill-empty", 0);
        assert_eq!(refill(&empty, Some(2)).unwrap(), Refill { idle: 0, added: 2 });
        let p = std::env::temp_dir().join(format!("kiln-xtask-refill-{}", std::process::id()));
        std::fs::write(&p, "").unwrap();
        assert!(refill(&p, Some(1)).is_err(), "not a fifo");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn jobserver_cli() {
        let a = |v: &[&str]| jobserver_cmd(v.iter().map(|s| (*s).to_owned()));
        assert_eq!(a(&["--help"]), Ok(None));
        assert!(a(&[]).is_err());
        assert!(a(&["drain"]).is_err());
        assert!(a(&["status", "--jobs", "x"]).is_err());
        let (path, _holder, _rm) = fifo("cli", 1);
        let p = path.display().to_string();
        let line = a(&["refill", "--fifo", &p, "--jobs=3"]).unwrap().unwrap();
        assert!(line.ends_with("1 idle, added 2: now 3"), "{line}");
        let line = a(&["status", "--fifo", &p, "--jobs", "3"]).unwrap().unwrap();
        assert!(line.ends_with("3 idle token(s) of 3"), "{line}");
    }

    #[test]
    fn tokens_return_on_panic() {
        let (path, _holder, _rm) = fifo("panic", 1);
        let c = Client::open(&path).unwrap();
        let _implicit = c.acquire();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let t = c.acquire();
            assert!(matches!(t.kind, Kind::Pool(b'+')));
            panic!("worker died");
        }));
        assert!(r.is_err());
        assert_eq!(idle(&path, 1), 1);
    }
}

/// The client over a terminal device, as a managed job server hands it out
/// (WP-5979).
#[cfg(all(test, target_os = "linux"))]
mod terminal_tests;

/// Every token is back at the normal end of a real process (WP-5979).
#[cfg(all(test, target_os = "linux"))]
mod exit_tests;

/// A signal delivered to a real (re-executed) process at each phase
/// (WP-1436).
#[cfg(all(test, target_os = "linux"))]
mod signal_tests;

/// The jobserver client of `scripts/neon-intrinsic-census.py` (WP-6078).
#[cfg(all(test, target_os = "linux"))]
mod census_tests;
