#!/usr/bin/env python3
"""Part 2 of WP-5609: wall time, one compiler process at a time, builds interleaved, and -ftime-trace splits.
usage: part2.py <out dir> [reps=5] [--core] [--dry]   Run only in a quiet window (nothing else building or testing)."""
import sys,os,json,time,subprocess,statistics as S,glob
import measure
P=measure.P; out=os.path.abspath(sys.argv[1]); reps=int(sys.argv[2]) if len(sys.argv)>2 and sys.argv[2].isdigit() else 5; dry='--dry' in sys.argv
B=[('B0','$B/bin/b0-4bfd999da',{}),('B1','$B/bin/b1-49cf57d12',{}),('B2','$B/bin/main-15068a2d8',{}),
   ('B2again','$B/bin/main-15068a2d8',{}),('X1','$B/bin/x1-toggles',{'KILN_X':'1'}),('Xall','$B/bin/x1-toggles',{'KILN_X':'1407'}),('XC','$B/bin/x1-toggles',{})]
FULL=[b for b in B]; THREE=[b for b in B if b[0] in('B0','B1','B2')]
U=[]
w1=[u for u in measure.units('w1') if not u[0].startswith('w1/reflect/')]+measure.units('refl161')
w2=measure.units('w2')
U+=[(u,FULL) for u in w2]+[(u,FULL) for u in w1]
U+=[(u,FULL) for u in measure.units('pchuse') if 'syntax-empty' not in u[0] or '/load-' in u[0]]
U+=[(u,FULL) for u in measure.units('w4') if '/syntax/' in u[0]]+[(u,THREE) for u in measure.units('w4') if '/obj/' in u[0]]
U+=[(u,THREE) for u in measure.units('w3')]
U+=[(u,THREE) for u in measure.units('w1@19') if not u[0].startswith('w1/reflect/')]+[(u,THREE) for u in measure.units('w2@19')]
if '--core' in sys.argv:   # shorter set: W2 and W4 syntax with five builds, W1 with four, PCH load, no level 19, no W3, no obj
    c5=[b for b in B if b[0] in('B0','B1','B2','X1','XC')]; c3=[b for b in B if b[0] in('B0','B1','B2','B2again')]
    U=[(u,c5) for u in w2]+[(u,c3) for u in w1]+[(u,c5) for u in measure.units('pchuse') if '/load-syntax-empty' in u[0]]+[(u,c5) for u in measure.units('w4') if '/syntax/' in u[0]]
if os.environ.get('PART2_ONLY'): U=[x for x in U if x[0][0] in os.environ['PART2_ONLY'].split(',')]   # smoke test
if dry:   # estimate from the recorded single-run user times
    t={}
    for f in glob.glob(P+'/data/*.jsonl'):
        for l in open(f):
            r=json.loads(l)
            if 'runs' in r: t.setdefault(r['id'],[]).append(min(x['ut'] for x in r['runs']))
    n=sum(len(b)*reps for _,b in U); s=sum(min(t.get(u[0],[0.3]))*len(b)*reps for u,b in U)
    print(len(U),'units',n,'runs, user time',round(s/60,1),'min; with start-up and system time about',round((s*1.15+n*0.02)/60,1),'min'); sys.exit()
os.makedirs(out,exist_ok=True); fo=open(out+'/wall.jsonl','a')
env0=dict(os.environ); env0.pop('KILN_X',None); env0.pop('KILN_XC',None)
load=lambda:open('/proc/loadavg').read().split()[:4]
json.dump(dict(start=time.ctime(),load=load(),tokens=open('/run/kiln/jobserver.jobs').read().strip(),cpus=os.cpu_count()),open(out+'/host.json','w'))
def pcase(bl): return bl if bl in('B0','B1') else 'B2' if bl.startswith('B2') else 'XT'
kiln=lambda d,u:d+('/kiln' if '/pch/c/' in u else '/kiln++')
for u in measure.units('pchbuild')+measure.units('pchbuildc'):          # each build reads the PCH it wrote itself
    for bl,d in(('B0',B[0][1]),('B1',B[1][1]),('B2',B[2][1]),('XT',B[4][1])):
        subprocess.run([kiln(d,u[0])]+[x.replace('%B',bl) for x in u[2]]+[u[1]],cwd=measure.ROOT,env=env0,check=True)
def go(cmd,env):
    t=time.perf_counter(); p=subprocess.Popen(cmd,cwd=measure.ROOT,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    _,st,ru=os.wait4(p.pid,0); p.returncode=st
    return (time.perf_counter()-t,ru.ru_utime,ru.ru_stime,st)
for (id,f,fl,mode),bs in U:
    r={b[0]:[] for b in bs}
    for k in range(reps+1):                      # round 0 warms the page cache and is dropped
        for i in range(len(bs)):
            bl,d,e=bs[(i+k)%len(bs)]             # rotate the order
            x=go([kiln(d,id)]+[a.replace('%B',pcase(bl)) for a in fl]+[f],{**env0,**e})
            if k: r[bl].append(x)
    fo.write(json.dumps(dict(id=id,load=load(),r=r))+'\n'); fo.flush()
# -ftime-trace of the three slowest W2 units and the slowest W1/W4 unit, 3 runs each
rows=[json.loads(l) for l in open(out+'/wall.jsonl')]
slow=lambda pre,n:[x['id'] for x in sorted((x for x in rows if x['id'].startswith(pre) and '@' not in x['id'] and '/pch/' not in x['id'] and '/pp/' not in x['id']),key=lambda x:-min(y[0] for y in x['r']['B2']))[:n]]
sel=[x for x in slow('w2/',99) if x.endswith('/emit')][:3]+slow('w1/',1)+slow('w4/',1); by={u[0]:u for u,_ in U}; res={}
for id in sel:
    _,f,fl,_=by[id]
    if '-fsyntax-only' in fl: fl=[x for x in fl if x!='-fsyntax-only']+['-S','-emit-llvm','-O0','-o','/dev/null']   # a trace is written only with an output
    for bl,d,e in(B[0],B[1],B[2]):
        for k in range(3):
            j=f'{out}/tt-{id.replace("/","_")}-{bl}-{k}.json'
            subprocess.run([kiln(d,id)]+fl+[f'-ftime-trace={j}',f],cwd=measure.ROOT,env=env0,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
json.dump(dict(end=time.ctime(),load=load(),traced=sel),open(out+'/host-end.json','w')); print('ALLDONE')
