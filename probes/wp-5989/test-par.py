#!/usr/bin/env python3
"""usage: <job server client> run -n 4 -- test-par.py <cargo test arguments>     (compile first with `cargo test --no-run`)

`cargo test`, with its test programs side by side instead of one after another, as a client of the job server in MAKEFLAGS:
one job token per running test program (the first one runs on the implicit slot), given back when that program ends.

How: cargo itself runs once with this script as its `runner`. The runner only RECORDS each test program (arguments, directory, environment, exactly
as cargo starts them) and cargo goes on to the next. What is not a test program under target/*/deps (a doctest, an example) is run at once, as ever.
Then the recorded programs run in parallel, the ones that took longest last time first. Each program's output is printed whole, when it ends.
A program that FAILS here is run once more alone, after all others: the report names both results, and it counts as failed if either run failed,
so a pass is never invented. RUST_TEST_THREADS is the threads per program. With --no-fail-fast or without, all programs run.
Exit code: 0 all passed, 101 a test program failed, else cargo's own.
"""
import json, os, re, select, signal, subprocess, sys, tempfile, time

REC = 'KILN_TEST_PAR_RECORD'
TRIPLES = ('X86_64_UNKNOWN_LINUX_GNU', 'AARCH64_UNKNOWN_LINUX_GNU')


def record(argv):
    prog = argv[0]
    if '/deps/' not in prog or os.path.basename(os.path.dirname(prog)) != 'deps':
        os.execvp(prog, argv)
    env = {k: v for k, v in os.environ.items() if k != REC and not re.fullmatch(r'CARGO_TARGET_\w+_RUNNER', k)}
    fd, tmp = tempfile.mkstemp(dir=os.environ[REC])
    with os.fdopen(fd, 'w') as f:
        json.dump({'argv': argv, 'cwd': os.getcwd(), 'env': env, 't': time.time_ns()}, f)
    os.rename(tmp, tmp + '.json')


class Tokens:
    """One implicit token and the bytes of the channel; a byte read is written back unchanged, exactly once."""

    def __init__(self):
        m = re.search(r'--jobserver-auth=fifo:(\S+)', os.environ.get('MAKEFLAGS', ''))
        self.fd = os.open(m[1], os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK | os.O_CLOEXEC) if m else None
        self.implicit = True
        self.held = 0

    def take(self):
        if self.implicit:
            self.implicit = False
            return b''
        if self.fd is None:
            return None
        try:
            b = os.read(self.fd, 1)
        except BlockingIOError:
            return None
        if b:
            self.held += 1
        return b or None

    def give(self, t):
        if t == b'':
            self.implicit = True
        else:
            os.write(self.fd, t)
            self.held -= 1


def main(args):
    me = os.path.abspath(__file__)
    td = os.environ.get('CARGO_TARGET_DIR', 'target')
    log = lambda s: print('[test-par] ' + s, flush=True)
    d = tempfile.mkdtemp(prefix='test-par.', dir=td)
    env = dict(os.environ, **{REC: d}, **{f'CARGO_TARGET_{t}_RUNNER': f'{me} --record' for t in TRIPLES})
    rc = subprocess.run(['cargo', 'test', *args], env=env).returncode
    jobs = []
    for n in os.listdir(d):
        if n.endswith('.json'):
            jobs.append(json.load(open(os.path.join(d, n))))
        os.unlink(os.path.join(d, n))
    os.rmdir(d)
    if rc:
        log(f'cargo itself failed, exit code {rc}')
        return rc
    name = lambda j: re.sub(r'-[0-9a-f]{16}$', '', os.path.basename(j['argv'][0]))
    key = lambda j: os.path.basename(j['cwd']) + '/' + name(j) + ' ' + ' '.join(j['argv'][1:])
    tf = os.path.join(td, 'test-par-times.json')
    try:
        times = json.load(open(tf))
    except (OSError, ValueError):
        times = {}
    jobs.sort(key=lambda j: (-times.get(key(j), 5.0), j['t']))
    log(f'{len(jobs)} test programs, side by side as job slots allow, {os.environ.get("RUST_TEST_THREADS", "default")} threads each')
    tok, run, failed, start, most, spent = Tokens(), {}, [], time.time(), 0, 0.0
    stop = []
    for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, lambda n, _: stop.append(n))

    def begin(j, t):
        out = tempfile.TemporaryFile()
        p = subprocess.Popen(j['argv'], cwd=j['cwd'], env=j['env'], stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)
        run[p.pid] = (p, j, t, out, time.time())

    def reap(p, j, t, out, t0):
        nonlocal spent
        dt = time.time() - t0
        spent += dt
        times[key(j)] = round(dt, 2)
        out.seek(0)
        sys.stdout.flush()
        print(f'     Running {name(j)} ({j["argv"][0]}) [{dt:.1f} s]', flush=True)
        while b := out.read(1 << 20):
            sys.stdout.buffer.write(b)
        sys.stdout.buffer.flush()
        return p.returncode

    queue = list(jobs)
    while (queue or run) and not stop:
        while queue and (t := tok.take()) is not None:
            begin(queue.pop(0), t)
        most = max(most, len(run))
        done = [k for k, v in run.items() if v[0].poll() is not None]
        for k in done:
            v = run.pop(k)
            tok.give(v[2])
            if reap(*v):
                failed.append(v[1])
        if not done:
            # Poll for a token only while a program waits for one; a slot is asked for by the empty channel, not by us.
            if queue and tok.fd is not None:
                select.select([tok.fd], [], [], 0.2)
            else:
                time.sleep(0.1)
    if stop:
        for p, *_ in run.values():
            try:
                os.killpg(p.pid, signal.SIGKILL)  # its own session, started above
            except ProcessLookupError:
                pass
        for p, _, t, *_ in run.values():
            p.wait()
            tok.give(t)
        log(f'signal {stop[0]}: stopped {len(run)} test programs, every token given back')
        return 128 + stop[0]
    wall = time.time() - start
    alone = []
    for j in failed:
        t = tok.take()
        begin(j, t)
        k, v = next(iter(run.items()))
        v[0].wait()
        run.pop(k)
        tok.give(t)
        alone.append((name(j), reap(*v)))
    try:
        json.dump(times, open(tf + '.new', 'w'))
        os.replace(tf + '.new', tf)
    except OSError:
        pass
    log(f'{len(jobs)} test programs, {len(failed)} failed; {wall:.0f} s for {spent:.0f} s of test programs, {most} at once at most')
    for n, r in alone:
        log(f'FAILED {n}: beside others; run again alone: ' + ('passed (it does not stand company, or it is flaky: look at both outputs)' if r == 0 else f'failed too, exit code {r}'))
    return 101 if failed else 0


if __name__ == '__main__':
    if sys.argv[1:2] == ['--record']:
        record(sys.argv[2:])
    else:
        sys.exit(main(sys.argv[1:]))
