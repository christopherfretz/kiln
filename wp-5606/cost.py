#!/usr/bin/env python3
# A and B must be built with the same profile (main-15068a2d8 is `release`): harness vs release alone is about +20 %.
"""cost.py A B OUT RUNS UNITS: interleaved runs of two kiln++ binaries; instructions:u (perf) and peak RSS. UNITS lines: name<TAB>args."""
import sys,os,shlex,subprocess,tempfile,statistics as S
A,B,out,runs,units=sys.argv[1:6]
def one(k,args):
    pf=tempfile.mktemp(); env=dict(os.environ); env.pop('MAKEFLAGS',None)
    p=subprocess.Popen(['perf','stat','-x,','-e','instructions:u','-o',pf,k]+args,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    _,st,ru=os.wait4(p.pid,0); p.returncode=0
    v=[int(l.split(',')[0]) for l in open(pf) if 'instructions' in l][0]; os.unlink(pf)
    return v,ru.ru_maxrss,os.waitstatus_to_exitcode(st)
U=[l.rstrip('\n').split('\t') for l in open(units) if l.strip()]; rows={}
with open(out,'w') as f:
    for r in range(int(runs)):
        for n,a in U:
            for s in ('AB' if r%2==0 else 'BA'):
                x=one(A if s=='A' else B,shlex.split(a)); rows.setdefault((n,s),[]).append(x); print(n,s,r,*x,sep='\t',file=f,flush=True)
print('unit\tinsn A\tinsn B\tdelta%\trss A MiB\trss B MiB\tdelta%\trc')
for n,_ in U:
    a,b=rows[n,'A'],rows[n,'B']; m=lambda x,i:S.median(y[i] for y in x)
    print(f"{n}\t{m(a,0):.6g}\t{m(b,0):.6g}\t{100*(m(b,0)/m(a,0)-1):+.3f}\t{m(a,1)/1024:.1f}\t{m(b,1)/1024:.1f}\t{100*(m(b,1)/m(a,1)-1):+.2f}\t{sorted({y[2] for y in a+b})}")
