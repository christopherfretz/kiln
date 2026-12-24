#!/usr/bin/env python3
"""usage: test-cmp.py SERIAL.log PARALLEL.log
The tests of two `cargo test` logs of one commit, by test program, name and result. Exit 0 only when both lists are the same and not empty.
Needed once per crate before a parallel test runner counts as a gate."""
import collections, re, sys


def read(path):
    c, prog, sums = collections.Counter(), '', 0
    for l in open(path, errors='replace'):
        if m := re.match(r'\s+Running .*?\((\S+?)-[0-9a-f]{16}\)', l):
            prog = m[1].rsplit('/', 1)[-1]
        elif m := re.match(r'\s+Doc-tests (\S+)', l):
            prog = 'doc ' + m[1]
        elif m := re.match(r'test (.+?) \.\.\. (ok|FAILED|ignored)', l):
            c[prog, m[1], m[2]] += 1
        elif m := re.match(r'test result: .*? (\d+) passed; (\d+) failed; (\d+) ignored', l):
            sums += sum(map(int, m.groups()))
    return c, sums


(a, sa), (b, sb) = read(sys.argv[1]), read(sys.argv[2])
for n, c, s in (('serial', a, sa), ('parallel', b, sb)):
    print(n, sum(c.values()), 'test lines,', s, 'by the result lines,', dict(collections.Counter(k[2] for k in c.elements())), len({k[0] for k in c}), 'programs')
for n, d in (('only serial', a - b), ('only parallel', b - a)):
    for k, v in sorted(d.items())[:20]:
        print(n, v, *k)
same = a == b and sum(a.values()) > 0 and sa == sb
print('SAME' if same else 'DIFFERENT')
sys.exit(0 if same else 1)
