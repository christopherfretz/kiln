#!/usr/bin/env python3
"""run.py <folder> <result.json> <compiler> [flags...]: compiles and runs every program of a folder, one program per compiler run.
Example: run.py out/p1 kiln19.json <kiln++> -fclang-compat=19      JOBS=<n> sets the number at once (default 4).
Answers: the exit code, `REJ <message>`, `CRASH <message>`, or `MISSING` (time or memory ran out: no answer, never "equal")."""
import concurrent.futures, json, os, pathlib, re, subprocess, sys, tempfile
folder, result, cmd = sys.argv[1], sys.argv[2], sys.argv[3:]
if subprocess.run(cmd + ['--version'], capture_output=True).returncode: sys.exit('the compiler does not start')
def one(src):
    with tempfile.TemporaryDirectory() as t:
        q = subprocess.run(['bash', '-c', 'ulimit -v 8388608; exec timeout -k 5 60 "$@"', 'x', *cmd, '-std=c++20', '-w', str(src), '-o', t + '/x'], capture_output=True, text=True)
        if q.returncode in (124, 137, -9): return 'MISSING'
        if q.returncode:
            crash = q.returncode not in (0, 1) or re.search(r'internal (compiler )?error|frontend command failed|PLEASE submit', q.stderr)
            return ('CRASH ' if crash else 'REJ ') + (re.findall(r'error: (.*)', q.stderr) or ['?'])[0][:90]
        try: return str(subprocess.run([t + '/x'], timeout=20).returncode)
        except subprocess.TimeoutExpired: return 'MISSING'
srcs = sorted(pathlib.Path(folder).glob('*.cpp'))
if not srcs: sys.exit('no programs in ' + folder)
with concurrent.futures.ThreadPoolExecutor(int(os.environ.get('JOBS', '4'))) as ex: r = dict(zip([s.stem for s in srcs], ex.map(one, srcs)))
json.dump(r, open(result, 'w'), indent=0); print(len(r), 'programs,', sum(v[0].isdigit() for v in r.values()), 'run,', sum(v == 'MISSING' for v in r.values()), 'without an answer')
