#!/usr/bin/env python3
"""corpus-noanswer.py ROOT < rows : which files of a corpus comparison gave no answer.
Rows, tab separated: file (relative to ROOT), exit code of the BASE compiler, its first error line (may be empty).
A file is an answer only if the base compiler does what the test expects: exit 0 for a test that must compile, an error of the test's own for a
compile-fail one. "file not found", "module ... not found", an unknown argument, a crash or a timeout is never an answer, also when both sides are equal.
Prints: files = answers + no answer, the reasons, and every file without an answer to stderr. Exit 1 if there are any."""
import collections, os, re, sys
R = sys.argv[1]
HARNESS = re.compile(r"file not found|no such file|module '[^']*' not found|unknown argument|unsupported option|cannot read the predefined|unable to (read|open|load)|memory allocation", re.I)
why = collections.Counter(); n = ok = 0; seen = set()
for line in sys.stdin:
    f, rc, err = (line.rstrip('\n').split('\t') + ['', ''])[:3]
    if not f or f in seen: continue
    seen.add(f); n += 1
    s = open(os.path.join(R, f), errors='replace').read()
    m = re.search(r'^//@ *expect: *(\S+)', s, re.M); e = m[1] if m else '?'
    if rc not in ('0', '1'): w = f'exit {rc}'
    elif rc == '1' and HARNESS.search(err): w = 'set-up: ' + HARNESS.search(err)[0].lower()[:40]
    elif e == 'compile-fail': w = None if rc == '1' else 'compile-fail test accepted (wrong level or flags?)'
    elif e == '?': w = None if rc == '0' else 'no expect line, rejected'
    else:
        w = None if rc == '0' else 'valid test rejected' + (', has module/pch/header-unit' if re.search(r'^//@ *(module|pch|header-unit):', s, re.M) else ', args with %{..}' if re.search(r'^//@ *args:.*%\{', s, re.M) else '')
    if w: why[w] += 1; print(f, w, sep='\t', file=sys.stderr)
    else: ok += 1
print(f'files {n} = answers {ok} + no answer {n - ok}')
for w, c in why.most_common(): print(f'{c:7} {w}')
sys.exit(ok != n)
