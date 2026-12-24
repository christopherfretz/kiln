#!/usr/bin/env python3
"""Wait until every real job of a hosted run is decided. Usage: run-wait.py <run id> [<WP>]
Ends at the first failed job, at a cancelled run (exit 3), or when all jobs but the `check*` summary jobs are green or skipped (seen twice).
The summary jobs exist only after the jobs they need, so "all green" also needs one of them in the list or a completed run."""
import json, subprocess, sys, time
run, name = sys.argv[1], (sys.argv[2:] or [''])[0]
once = '--once' in sys.argv
def get(path, *a):
    r = subprocess.run(['gh', 'api', path, *a], capture_output=True, text=True)
    return r.stdout if r.returncode == 0 else None
seen = 0
while True:
    head = get(f'repos/christopherfretz/kiln/actions/runs/{run}')
    raw = get(f'repos/christopherfretz/kiln/actions/runs/{run}/jobs?per_page=100&filter=latest')
    if head and raw:
        h, d = json.loads(head), json.loads(raw)
        jobs = d['jobs']
        assert d['total_count'] == len(jobs), 'more than one page of jobs'
        real = [j for j in jobs if not j['name'].startswith('check')]
        summ = [j for j in jobs if j['name'].startswith('check')]
        bad = [j['name'] + ' ' + j['conclusion'] for j in jobs if j['status'] == 'completed' and j['conclusion'] not in ('success', 'skipped')]
        wait = [j['name'] for j in real if j['status'] != 'completed']
        green = sum(j['conclusion'] == 'success' for j in real)
        line = f"{time.strftime('%T')} {name} run {run} {h['head_sha']} {h['status']}: {green} green, {len(wait)} open, summary jobs {[j['status'] for j in summ]}"
        real_bad = [b for b in bad if not b.endswith(' cancelled')]
        if real_bad: print('FAILED', line, real_bad); sys.exit(1)
        if bad: print('CANCELLED (no job failed; wait for a new run)', line, len(bad), 'jobs'); sys.exit(3)
        ok = green and not wait and (summ or h['status'] == 'completed')
        seen = seen + 1 if ok else 0
        if seen >= 2: print('GREEN', line); sys.exit(0)
        if once: print('OPEN', line, wait[:12]); sys.exit(2)
    time.sleep(75)
