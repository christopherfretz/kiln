#!/usr/bin/env python3
"""Aggregates llvmtally per-TU JSON into the numbers for the report."""
import json, glob, os, re, sys
from collections import Counter, defaultdict
outdir = sys.argv[1] if len(sys.argv) > 1 else '/build/llvmtally/out'
rows = []
for f in sorted(glob.glob(os.path.join(outdir, '*.json'))):
    d = json.load(open(f)); lib = os.path.basename(f).split('__')[0]
    t = f[:-5] + '.time'
    rss = None; wall = None
    if os.path.exists(t):
        s = open(t).read()
        m = re.search(r'Maximum resident set size \(kbytes\): (\d+)', s); rss = int(m.group(1)) if m else None
        m = re.search(r'Elapsed \(wall clock\) time \(h:mm:ss or m:ss\): ([\d:.]+)', s)
        if m:
            p = [float(x) for x in m.group(1).split(':')]; wall = p[-1] + 60 * p[-2] + (3600 * p[-3] if len(p) > 2 else 0)
    d['lib'] = lib; d['rss'] = rss; d['wall'] = wall; rows.append(d)
def pct(a, b): return f'{100.0*a/b:.2f}%' if b else '-'
APIS = ['lookup_in_namespace', 'resolve_ns_path', 'ns_closure']
for scope in ['Support', 'IR', 'all']:
    R = [r for r in rows if scope == 'all' or r['lib'] == scope]
    ok = [r for r in R if r.get('parse_ok')]
    print(f'\n=== {scope}: TUs {len(R)}, parsed {len(ok)}, failed {len(R)-len(ok)}')
    for r in R:
        if not r.get('parse_ok'): print('  FAIL', os.path.basename(r['file']), r.get('errors'), (r.get('first_error') or '')[:160])
    g = sum(r['groups'] for r in ok); mt = sum(r['moves_total'] for r in ok); mr = sum(r['moves_run'] for r in ok)
    capped = sum(1 for r in ok if r['capped']); q = sum(r['queries'] for r in ok)
    qk = Counter();  [qk.update(r['query_kinds']) for r in ok]
    print(f'  groups {g}, moves {mt} (run {mr}; {capped} TUs capped), queries/TU {q} (kinds {dict(qk)}), paths {sum(r["paths"] for r in ok)}, closure ns {sum(r["closure_ns"] for r in ok)}, TUs with 0 moves {sum(1 for r in ok if r["moves_run"]==0)}')
    for api in APIS:
        oc = Counter()
        for r in ok:
            for k, v in r['outcome'].items():
                a, o = k.split('|'); 
                if a == api: oc[o] += v
        n = sum(oc.values())
        print(f'  [{api}] total {n}: ' + ', '.join(f'{k} {v} ({pct(v,n)})' for k, v in oc.most_common()))
        rc = Counter()
        for r in ok:
            for k, v in r['rule'].items():
                a, rule = k.split('|')
                if a == api: rc[rule] += v
        nr = sum(rc.values())
        if nr:
            print('    rules (primary): ' + ', '.join(f'{k} {v} ({pct(v,nr)} of refusals, {pct(v,n)} of queries)' for k, v in rc.most_common()))
            ra = Counter()
            for r in ok:
                for k, v in r['rule_all'].items():
                    a, rule = k.split('|')
                    if a == api: ra[rule] += v
            print('    rules (all met): ' + ', '.join(f'{k} {v}' for k, v in ra.most_common()))
        bd = defaultdict(Counter)
        for r in ok:
            for k, v in r['by_dest'].items():
                a, dk, o = k.split('|')
                if a == api: bd[dk][o] += v
        for dk, c in sorted(bd.items()):
            t = sum(c.values()); print(f'    dest {dk}: {t} queries, refused {pct(c["refused"], t)}')
        if api == 'lookup_in_namespace':
            bq = defaultdict(Counter)
            for r in ok:
                for k, v in r['by_qkind'].items():
                    a, qq, o = k.split('|'); bq[qq][o] += v
            for qq, c in sorted(bq.items()):
                t = sum(c.values()); print(f'    qkind {qq}: {t}, refused {pct(c["refused"], t)}, notfound {pct(c["notfound"], t)}')
            bm = defaultdict(Counter)
            for r in ok:
                for k, v in r['by_mkind'].items():
                    a, mk, o = k.split('|')
                    if a == api: bm[mk][o] += v
            for mk, c in sorted(bm.items(), key=lambda x: -sum(x[1].values())):
                t = sum(c.values()); print(f'    moved kind {mk}: {t}, refused {pct(c["refused"], t)}')
            # rule x dest
            # blame kinds per rule
            bk = defaultdict(Counter); bw = defaultdict(Counter); vv = defaultdict(Counter)
            for r in ok:
                for k, v in r['blame'].items():
                    a, rule, kind = k.split('|')
                    if a == api: bk[rule][kind] += v
                for k, v in r['blame_where'].items():
                    a, rule, w = k.split('|')
                    if a == api: bw[rule][w] += v
                for k, v in r['variant'].items():
                    a, rule, w = k.split('|')
                    if a == api: vv[rule][w] += v
            for rule, _ in rc.most_common():
                print(f'    blame {rule}: kinds {dict(bk[rule].most_common())}; where {dict(bw[rule])}; variant {dict(vv[rule])}')
            # per-TU refusal rate distribution
            rates = []
            for r in ok:
                tot = sum(v for k, v in r['outcome'].items() if k.startswith(api))
                ref = r['outcome'].get(api + '|refused', 0)
                if tot: rates.append((ref / tot, os.path.basename(r['file']), tot))
            rates.sort()
            if rates:
                print(f'    per-TU refusal rate: min {rates[0][0]:.3f}, median {rates[len(rates)//2][0]:.3f}, max {rates[-1][0]:.3f} ({rates[-1][1]}); TUs with 0 refusals {sum(1 for x in rates if x[0]==0)}')
    # timing
    import statistics as st
    pm = [r['parse_ms'] for r in ok]; 
    vm = [r['query']['mean_us'] for r in ok if r['moves_run']]
    vmax = [r['query']['max_us'] for r in ok if r['moves_run']]
    nq = [r['queries'] for r in ok if r['moves_run']]
    rs = [r['rss'] for r in R if r['rss']]
    wl = [r['wall'] for r in R if r['wall']]
    if pm:
        print(f'  parse ms: median {st.median(pm):.0f}, max {max(pm):.0f}')
    if vm:
        tot_q = sum(r['query']['sum_us'] for r in ok); tot_v = sum(r['moves_run'] for r in ok)
        lookups = sum(sum(v for k, v in r['outcome'].items()) for r in ok)
        print(f'  per-view query time (all APIs): mean-of-TU-means {st.mean(vm)/1e3:.1f} ms, median {st.median(vm)/1e3:.1f} ms, max view {max(vmax)/1e3:.1f} ms; overall {tot_q/max(tot_v,1)/1e3:.1f} ms/view, {tot_q/max(lookups,1):.0f} us/query; setup max {max(r["setup"]["max_us"] for r in ok if r["moves_run"]):.1f} us')
    if rs:
        print(f'  RSS MB: median {st.median(rs)/1024:.0f}, max {max(rs)/1024:.0f} ({[os.path.basename(r["file"]) for r in R if r["rss"]==max(rs)][0]}); wall s: median {st.median(wl):.1f}, max {max(wl):.1f}, sum {sum(wl):.0f}')
print('\n=== examples (top rules)')
ex = defaultdict(list)
for r in rows:
    for e in r.get('examples', []):
        ex[(e['api'], e['rule'])].append((os.path.basename(r['file']), e))
for k, v in sorted(ex.items(), key=lambda x: -len(x[1])):
    print(k, len(v))
    seen = set()
    for tu, e in v:
        key = (e['blame'], e['query'])
        if key in seen: continue
        seen.add(key)
        print(f'   {tu} | move {e["move"]} | query {e["query"]} | blame {e["blame"]} ({e["blame_kind"]}) {e["at"]} | rules {e["rules"]}')
        if len(seen) >= 6: break
print('\n=== sanity')
for r in rows:
    for s in r.get('sanity', []):
        print(' ', os.path.basename(r['file']), '|', s['move'], '|', s['query'], '|', s['verdict'][:300])
print('\n=== harness errors')
for r in rows:
    if r.get('harness_err'): print(' ', os.path.basename(r['file']), r['harness_err'])
