#!/usr/bin/env python3
"""A managed job server for xtask's tests: a pseudo-terminal pair whose slave
side is the clients' path (spec/harness.md "Jobserver").

usage: terminal-job-server.py TOKENS [cooked] [parmrk] [unowned] [late] [busy]

The tokens are the bytes `a`, `b`, ... , so a client that writes back another
byte than it read, or one more, is seen. Every byte that comes back is given out
again. `cooked` leaves the terminal in its default mode (echo, line mode).
`parmrk` sets that one translation: a byte 0xff is read twice.
`unowned` does not make it this session's controlling terminal. `late` gives a
token out again 10 ms after it came back. `busy` makes the first look of
`settle` fail as it does while a client's `read` is still open.

Prints the path, then answers each line on stdin:
  settle N B  wait (30 s at most) until N tokens lie idle and B have come
              back, look again a moment later, and print the idle ones sorted,
              with the count that ever came back
  give X    put the byte X in
  hangup    close both sides
End of file on stdin ends it.
"""

import array
import fcntl
import os
import select
import signal
import sys
import termios
import time

count, options = int(sys.argv[1]), sys.argv[2:]
os.setsid()
signal.signal(signal.SIGHUP, signal.SIG_IGN)  # sent to the session's leader by `hangup`
master, slave = os.openpty()
if "cooked" not in options:
    mode = termios.tcgetattr(slave)
    mode[0] = termios.PARMRK if "parmrk" in options else 0
    mode[1] = mode[3] = 0
    mode[6][termios.VMIN], mode[6][termios.VTIME] = 1, 0
    termios.tcsetattr(slave, termios.TCSANOW, mode)
os.set_blocking(master, False)
os.set_blocking(slave, False)
if "unowned" not in options:
    fcntl.ioctl(slave, termios.TIOCSCTTY, 0)
os.write(master, bytes(range(ord("a"), ord("a") + count)))
print(os.ttyname(slave), flush=True)
came_back = 0


def serve(seconds):
    """Give out again what comes back; whether stdin has a line."""
    global came_back
    ready = select.select([0] if master is None else [0, master], [], [], seconds)[0]
    if master in ready:
        data = os.read(master, 1024)
        came_back += len(data)
        if "late" in options:
            time.sleep(0.01)
        os.write(master, data)
    return 0 in ready


def idle():
    n = array.array("i", [0])
    fcntl.ioctl(slave, termios.FIONREAD, n)
    return n[0]


def look():
    """The idle tokens. BlockingIOError: a client's `read` is open, which keeps
    every other reader out, also when the tokens are there and it has not
    woken up yet."""
    if "busy" in options:
        options.remove("busy")
        raise BlockingIOError
    return os.read(slave, 1024) if idle() else b""


def settle(want, back):
    until = time.monotonic() + 30
    while True:
        while (idle() < want or came_back < back) and time.monotonic() < until:
            serve(0.005)
        moment = time.monotonic() + 0.1
        while time.monotonic() < moment:
            serve(0.005)
        try:
            tokens = look()
            break
        except BlockingIOError:
            if time.monotonic() > until:
                sys.exit("terminal-job-server.py: a client's read has been open for 30 s, with tokens idle")
    os.write(master, tokens)
    print("".join(sorted(tokens.decode("latin-1"))), came_back, flush=True)


while True:
    if not serve(None):
        continue
    words = sys.stdin.buffer.raw.readline().split()
    if not words:
        break
    if words[0] == b"settle":
        settle(int(words[1]), int(words[2]))
    elif words[0] == b"give":
        os.write(master, words[1])
        print("given", flush=True)
    elif words[0] == b"hangup":
        os.close(master)
        os.close(slave)
        master = None
        print("closed", flush=True)
