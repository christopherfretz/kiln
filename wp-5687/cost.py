#!/usr/bin/env python3
"""cost.py OUT RUNS units.list spec...   spec = label:binary:ENV=V,ENV=V:extra flags
interleaved; instructions:u (perf stat), wall, user cpu, peak RSS; medians."""
import sys,os,shlex,time,subprocess,tempfile,statistics as st
out,runs,units=sys.argv[1],int(sys.argv[2]),sys.argv[3]
specs=[s.split(':') for s in sys.argv[4:]]
U=[l.rstrip('\n').split('\t') for l in open(units) if l.strip()]
rows={}
def one(b,env,extra,args):
    e={k:v for k,v in os.environ.items() if k!='MAKEFLAGS' and not k.startswith('KILN')}
    for kv in env.split(','):
        if kv: k,v=kv.split('=',1); e[k]=v
    pf=tempfile.mktemp()
    cmd=['perf','stat','-x,','-e','instructions:u','-o',pf,b]+shlex.split(extra)+args
    t=time.monotonic(); p=subprocess.Popen(cmd,env=e,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    _,s,ru=os.wait4(p.pid,0); p.returncode=0; t=time.monotonic()-t
    v=[int(l.split(',')[0]) for l in open(pf) if 'instructions' in l][0]; os.unlink(pf)
    return v,t,ru.ru_utime,ru.ru_maxrss,os.waitstatus_to_exitcode(s)
with open(out,'w') as f:
    for r in range(runs):
        for n,a in U:
            for l,b,env,x in (specs if r%2==0 else specs[::-1]):
                m=one(b,env,x,shlex.split(a)); rows.setdefault((n,l),[]).append(m)
                f.write('\t'.join(map(str,(n,l,r)+m))+'\n'); f.flush()
print('unit\tspec\tinstr(M)\tdI%\twall_s\tdW%\tuser_s\tRSS_MiB\tdRSS_MiB\trc')
for n,_ in U:
    base=None
    for l,*_ in specs:
        x=rows[n,l]; md=[st.median(y[i] for y in x) for i in range(4)]
        base=base or md
        print(f"{n}\t{l}\t{md[0]/1e6:.1f}\t{100*(md[0]/base[0]-1):+.3f}\t{md[1]:.3f}\t{100*(md[1]/base[1]-1):+.2f}\t{md[2]:.3f}\t{md[3]/1024:.1f}\t{(md[3]-base[3])/1024:+.1f}\t{sorted({y[4] for y in x})}")
