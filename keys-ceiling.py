#!/usr/bin/env python3
"""keys-ceiling.py WORKTREE XTASK KILN++ [BASE]: measures every added or changed conformance test of WORKTREE's HEAD alone with the
written-reference keys sweep and compares it with its [aarch64] line in keys-sweep-per-test.txt. An x86_64 host does not check that
list itself; CI's arm lanes do. XTASK must be built in WORKTREE. Exit 1: a line is missing or too low."""
import os,re,subprocess as S,sys
from concurrent.futures import ThreadPoolExecutor as T
w,x,k=sys.argv[1:4]; g=lambda *a: S.run(['git','-C',w,*a],capture_output=True,text=True,check=True).stdout
b=sys.argv[4] if len(sys.argv)>4 else g('merge-base','origin/main','HEAD').strip()
ts=[f for f in g('diff','--name-only','--diff-filter=AMR',b,'HEAD','--','tests/conformance').split('\n') if f.endswith(('.cpp','.cppm')) and '/Inputs/' not in f]
have={}; on=False
for l in open(w+'/tests/written_refs_census/keys-sweep-per-test.txt'):
    if l.startswith('['): on=l.strip()=='[aarch64]'
    elif on and l.strip() and l[0]!='#':
        p=l.split(); have[p[0]]={a.rsplit('=',1)[0]:int(a.rsplit('=',1)[1]) for a in p[1:]}
env=dict(os.environ,KILN_GCC=os.environ.get('KILN_GCC') or os.environ['KILN_BUILD']+'/gcc16/usr/local/bin/g++',KILN_REQUIRE_GCC='1')
def one(t):
    r=S.run(['nice','-n','15',x,'test','-j','1','--compiler',k,'--written-ref-keys-sweep',t],capture_output=True,text=True,cwd=w,env=env)
    o=r.stdout+r.stderr; m=re.search(r'place-incomplete:(.*?)written-rows',o); s='0 skipped' not in o
    return t,r.returncode,{a:int(n) for a,n in re.findall(r'(unswept:\S+|unrecorded-selection) (\d+)',m.group(1))} if m else None,s
bad=0; none=[]
with T(3) as ex:
    for t,rc,c,s in ex.map(one,ts):
        if rc: bad+=1; print(f'FAILS UNDER THE SWEEP {t} rc={rc}: run it alone with --written-ref-keys-sweep'); continue
        if c is None:
            cf=re.search(r'^//@ expect: *compile-fail',open(w+'/'+t,errors='replace').read(),re.M)
            none.append(t+(' (compile-fail: the runner never sweeps it, needs no line)' if cf else ' (no census printed: look why)')); continue
        for a,n in c.items():
            if n>have.get(t,{}).get(a,0): bad+=1; print(f'MISSING LINE {t} {a}={n} (listed {have.get(t,{}).get(a,0)})')
print(f'{len(ts)} changed tests, {bad} problems, {len(none)} not swept'); [print('  not swept:',n) for n in none[:12]]
sys.exit(bad>0)
