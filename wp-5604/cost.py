#!/usr/bin/env python3
"""cost.py KILN MODE OUT RUNS unit-list: interleaved on/off runs.
MODE insn: instructions:u (perf stat) and peak RSS (wait4 maxrss). MODE wall: wall time and peak RSS, no perf.
unit-list lines: name<TAB>shell arguments. Raw rows to OUT (tsv): name state run insn_or_seconds rss_kib rc"""
import sys,os,shlex,time,subprocess,tempfile,statistics
kiln,mode,out,runs,units=sys.argv[1:6]; runs=int(runs)
def one(args,state):
    env=dict(os.environ); env.pop('MAKEFLAGS',None)
    if state=='off': env['KILN_STARTUP_SUMMARY']='0'
    else: env.pop('KILN_STARTUP_SUMMARY',None)
    cmd=[kiln]+args; pf=None
    if mode=='insn':
        pf=tempfile.mktemp()
        cmd=['perf','stat','-x,','-e','instructions:u','-o',pf]+cmd
    t=time.monotonic()
    p=subprocess.Popen(cmd,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    _,st,ru=os.wait4(p.pid,0); p.returncode=0
    t=time.monotonic()-t
    # with perf, maxrss of the waited tree is the larger of perf and its child
    v=t
    if pf:
        v=[int(l.split(',')[0]) for l in open(pf) if 'instructions' in l][0]; os.unlink(pf)
    return v,ru.ru_maxrss,os.waitstatus_to_exitcode(st)
rows={}
with open(out,'w') as f:
    U=[l.rstrip('\n').split('\t') for l in open(units) if l.strip()]
    for r in range(runs):
        for n,a in U:
            for s in (('off','on') if r%2==0 else ('on','off')):
                v,m,rc=one(shlex.split(a),s)
                rows.setdefault((n,s),[]).append((v,m,rc)); f.write(f"{n}\t{s}\t{r}\t{v}\t{m}\t{rc}\n"); f.flush()
print("unit\toff\ton\tdelta%\trss_off_MiB\trss_on_MiB\trss_delta%\trc")
for n,_ in U:
    a,b=rows[n,'off'],rows[n,'on']; md=lambda x,i:statistics.median(y[i] for y in x)
    print(f"{n}\t{md(a,0):.6g}\t{md(b,0):.6g}\t{100*(md(b,0)/md(a,0)-1):+.2f}\t{md(a,1)/1024:.1f}\t{md(b,1)/1024:.1f}\t{100*(md(b,1)/md(a,1)-1):+.2f}\t{sorted({x[2] for x in a+b})}")
