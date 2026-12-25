#!/usr/bin/env python3
"""Counts the uncertified written-reference keys of one translation unit by kind and by place (WP-6544).

usage: count.py <kiln++> <file.cpp> [--level 22|19] [--places N] [--dump FILE] [-- <compiler flags>]

example: count.py path/to/kiln++ bed.cpp --level 19 -- -std=gnu++23 --gcc-install-dir=<GCC folder>

A key is uncertified when its line in the dump ends in cert=0. It is "own" when it has unaccounted lookups itself, and
"held" when it only relies on another uncertified key. The place of a key is the position of the template it is about,
and the function's name for a deduction, which has no position in the dump. The numbers depend on the target, the library
headers, the language mode and the level: write all four beside every number.
"""
import argparse
import collections
import re
import subprocess
import sys

KEY = re.compile(r"keys  key=([\w-]+):(.*) rows=\d+ unaccounted=(\d+)(.*) cert=([01])$")


def plain(name):
    """The name without template arguments and parameters: a deduction key has no position."""
    out, depth = "", 0
    for i, c in enumerate(name):
        if c == "(" and depth == 0 and out:
            break
        if c == "<" and not out.endswith("operator"):
            depth += 1
        elif c == ">" and depth and name[i - 1] != "-":
            depth -= 1
        elif depth == 0:
            out += c
    return out


def place_of(name):
    """The first position outside the template arguments, else the first one at all, else the name."""
    depth, i = 0, 0
    while i < len(name):
        c = name[i]
        if name.startswith("operator", i):
            m = re.match(r"operator(?:<=>|<<|>>|->|<|>)?=?", name[i:])
            i += m.end()
            continue
        if c in "<({":
            depth += 1
        elif c in ">)}" and name[i - 1] != "-":
            depth -= 1
        elif c == "@" and depth == 0:
            m = re.match(r"@([^@<>:]*:\d+|\d+):\d+", name[i:])
            if m:
                return m[1]
        i += 1
    m = re.search(r"@([^@<>:]*:\d+|\d+):\d+", name)
    return m[1] if m else plain(name)


def main():
    argv = sys.argv[1:]
    flags = []
    if "--" in argv:
        i = argv.index("--")
        argv, flags = argv[:i], argv[i + 1 :]
    p = argparse.ArgumentParser(usage=__doc__)
    p.add_argument("compiler")
    p.add_argument("file")
    p.add_argument("--level", default="22", choices=["19", "22"])
    p.add_argument("--places", type=int, default=40)
    p.add_argument("--dump", help="also write the whole dump here")
    a = p.parse_args(argv)
    cmd = [a.compiler, f"-fclang-compat={a.level}", *flags, "-fsyntax-only", "-fkiln-written-ref-keys"]
    r = subprocess.run([*cmd, "-fkiln-dump-written-refs", a.file], capture_output=True, text=True, errors="replace")
    if r.returncode:
        sys.exit(f"the compiler returned {r.returncode}:\n{r.stderr[:2000]}")
    if a.dump:
        with open(a.dump, "w") as f:
            f.write(r.stdout)
    keys = {}
    for line in r.stdout.splitlines():
        if m := KEY.match(line):
            keys[m[1], m[2]] = (m[3] != "0", m[5] == "1")
    if not keys:
        sys.exit("no key in the dump: is this a compiler with -fkiln-written-ref-keys?")
    kinds = collections.defaultdict(lambda: [0, 0, 0])
    places = collections.defaultdict(lambda: [0, 0, set(), ""])
    for (kind, name), (own, cert) in keys.items():
        k = kinds[kind]
        k[0] += 1
        if cert:
            continue
        k[1] += 1
        k[2] += own
        q = places[place_of(name)]
        q[0] += 1
        q[1] += own
        q[2].add(kind)
        q[3] = q[3] or plain(name).split("@")[0]
    total = [sum(k[i] for k in kinds.values()) for i in range(3)]
    print(f"level {a.level}: {total[0]} keys, {total[1]} uncertified, {total[2]} of them with own misses")
    print(f"\n{'kind':16}{'keys':>7}{'uncertified':>13}{'own':>7}")
    for kind, k in sorted(kinds.items()):
        print(f"{kind:16}{k[0]:7}{k[1]:13}{k[2]:7}")
    order = sorted(places.items(), key=lambda x: (-x[1][0], x[0]))
    print(f"\nthe {min(a.places, len(order))} largest of {len(order)} places")
    print(f"{'place':32}{'uncertified':>12}{'own':>6}  kinds, name")
    for where, q in order[: a.places]:
        print(f"{where:32}{q[0]:12}{q[1]:6}  {','.join(sorted(q[2]))}  {q[3]}")


if __name__ == "__main__":
    main()
