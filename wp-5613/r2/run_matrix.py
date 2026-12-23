#!/usr/bin/env python3
"""run_matrix.py <main kiln++> <head kiln++> <dir> [modes]: every program of <dir>, levels 22 and 19; records off, dump alone, keys alone, keys + dump.
Reports: a head run that crashes, times out or fails an internal check; a head verdict (rc, error lines) that differs from records off;
a head verdict that differs from main's where main neither crashed nor failed a check. rc 0 only if nothing is reported."""
import subprocess,sys,os,re
from concurrent.futures import ThreadPoolExecutor
from collections import Counter
M,H,D=sys.argv[1:4]
MODES={'off':[],'dump':['-fkiln-dump-written-refs'],'keys':['-fkiln-written-ref-keys'],'both':['-fkiln-written-ref-keys','-fkiln-dump-written-refs']}
def run(k,f,lv,m,verify=False):
    std=re.search(r'\.(c\+\+\d\d)\.cpp$',f).group(1)
    a=[k,'--target=x86_64-unknown-linux-gnu','-std='+std,'-fsyntax-only','-fclang-compat='+lv]+(['-freflection'] if std=='c++26' else [])+MODES[m]+[f]
    env=dict(os.environ); env.pop('KILN_VERIFY_WRITTEN_REFS',None)
    if verify: env['KILN_VERIFY_WRITTEN_REFS']='1'
    try: p=subprocess.run(['bash','-c','ulimit -c 0; ulimit -v 8388608; exec nice -n 15 "$@"','x']+a,capture_output=True,timeout=120,cwd=D,env=env)
    except subprocess.TimeoutExpired: return ('TIMEOUT','','')
    e=p.stderr.decode(errors='replace'); errs='\n'.join(l for l in e.splitlines() if 'error:' in l or 'overflow' in l or 'panicked' in l)
    return (p.returncode,errs,p.stdout.decode(errors='replace'))
KILLED=('TIMEOUT',-9,137)
def bad(r): return r[0]=='TIMEOUT' or r[0] not in (0,1) or 'internal check failed' in r[1] or 'panicked' in r[1]
def one(j):
    f,lv=j; out=[]; c=Counter()
    off=run(H,f,lv,'off'); moff=run(M,f,lv,'off')
    if off[:2]!=moff[:2]: out.append(f'OFF-DIFFERS {f} L{lv}')
    c['ok' if off[0]==0 else 'rejected']+=1
    for r,w in((off,'head'),(moff,'main')):
        if r[0] in KILLED: out.append(f'MISSING {f} L{lv} off {w}')
    for m in ('dump','keys','both','verify'):
        v=m=='verify'; h=run(H,f,lv,'both' if v else m,v); x=run(M,f,lv,'both' if v else m,v)
        for r,w in((h,'head'),(x,'main')):
            if r[0] in KILLED: out.append(f'MISSING {f} L{lv} {m} {w} {r[0]}')
        if bad(h): out.append(f'HEAD-BAD {f} L{lv} {m} rc={h[0]} {h[1][:220]}')
        elif h[:2]!=off[:2]: out.append(f'HEAD-VERDICT {f} L{lv} {m} rc={h[0]} off={off[0]} {h[1][:200]}')
        if bad(x): c['main bad '+m]+=1
        elif h[:2]!=x[:2]: out.append(f'VS-MAIN {f} L{lv} {m} {x[0]} -> {h[0]}')
        elif h[2]!=x[2]: c['dump differs from main '+m]+=1
        if m=='both': c['cert=1 keys']+=h[2].count('cert=1'); c['cert=0 keys']+=h[2].count('cert=0')
    return out,c
jobs=[(f,lv) for f in sorted(os.listdir(D)) if f.endswith('.cpp') for lv in ('22','19')]
T=Counter(); n=0
with ThreadPoolExecutor(int(os.environ.get('J','8'))) as ex:
    for out,c in ex.map(one,jobs):
        T.update(c); n+=len(out)
        for o in out: print(o,flush=True)
print('programs',len(jobs)//2,'runs',len(jobs)*4,'reported',n); print(dict(T)); sys.exit(n!=0)
