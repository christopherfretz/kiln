#!/usr/bin/env python3
"""measure.py <plan: w1|w2|...> <out.jsonl> <reps> <jobs> <label=compiler>...
Per unit x build: `reps` runs under perf stat (instructions:u, page-faults, user time) with ru_maxrss,
then one -fkiln-memory-report run and one -fconstexpr-report run (not measured)."""
import sys, os, subprocess, json, re, tempfile, threading, queue
P='$B/wp-5609-probes'; ROOT='$B/worktrees/wp-5609'
G16=f'--gcc-toolchain={P}/gcc16-deb/root/usr'
def bench():
    u=[]
    for g in ('frontend','oven','overload','pp','reflect'):
        d=f'{ROOT}/bench/{g}'
        for f in sorted(os.listdir(d)):
            if not f.endswith('.cpp'): continue
            p=f'{d}/{f}'; t=open(p).read()
            dv={'std':'c++26','mode':'syntax'}; args=[]
            for m in re.finditer(r'^//@ ([a-z-]+): *(.*)$',t,re.M):
                if m[1]=='args': args+=m[2].split()
                else: dv[m[1]]=m[2].strip()
            if 'generate' in dv: p=f'{P}/gen/{f}'
            mf={'syntax':['-fsyntax-only'],'pp':['-E','-o','/dev/null'],'emit-llvm':['-S','-emit-llvm','-o','/dev/null'],'obj':['-c','-o','/dev/null']}[dv['mode']]
            if g=='reflect': args.append(G16)
            u.append((f'w1/{g}/{f[:-4]}',p,[f"-std={dv['std']}"]+mf+args,dv['mode']))
    return u
def headers():
    u=[]
    for lib,fl in (('libstdcxx',[]),('libcxx',['-stdlib=libc++'])):
        for s in ('17','20','23'):
            for mode,mf in (('syntax',['-fsyntax-only']),('emit',['-S','-emit-llvm','-O0','-o','/dev/null'])):
                u.append((f'w2/{lib}/cxx{s}/{mode}',f'{P}/units/all-{lib}.cpp',[f'-std=c++{s}']+mf+fl,'syntax' if mode=='syntax' else 'emit-llvm'))
    return u
def units(plan):
    r=[]
    for p in plan.split('+'):
        base,_,lv=p.partition('@')
        L={'w1':bench,'w2':headers}[base]() if base in('w1','w2') else [tuple(x) for x in json.load(open(f'{P}/{base}.json'))]
        if lv: L=[(a+'@'+lv,b,c+[f'-fclang-compat={lv}'],m) for a,b,c,m in L]
        r+=L
    return r
def run1(cc,flags,f):
    with tempfile.NamedTemporaryFile('r') as t:
        p=subprocess.Popen(['perf','stat','-x,','-e','instructions:u,page-faults','-o',t.name,cc]+flags+[f],cwd=ROOT,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
        err=p.stderr.read(); _,st,ru=os.wait4(p.pid,0); p.returncode=st
        c={}
        for l in t.read().splitlines():
            x=l.split(',')
            if len(x)>2: c[x[2]]=x[0]
        return dict(ins=int(c.get('instructions:u',0)),pf=int(c.get('page-faults',0)),rss=ru.ru_maxrss,ut=ru.ru_utime,rc=st,err=err.decode(errors='replace')[-300:] if st else '')
def main():
    plan,out,reps,jobs=sys.argv[1],sys.argv[2],int(sys.argv[3]),int(sys.argv[4])
    B=[a.split('=',1) for a in sys.argv[5:]]
    q=queue.Queue(); lock=threading.Lock(); fo=open(out,'a')
    for u in units(plan):
        for b in B: q.put((u,b))
    def work():
        while True:
            try: (id,f,fl,mode),(bl,cc)=q.get_nowait()
            except queue.Empty: return
            fl=[x.replace('%B',bl) for x in fl]
            r=dict(id=id,build=bl,flags=fl,runs=[run1(cc,fl,f) for _ in range(reps)])
            if mode not in('pp','pch'):
                x=subprocess.run([cc]+fl+['-fkiln-memory-report',f],cwd=ROOT,capture_output=True,text=True,errors='replace')
                r['mem']={m[1]:[int(m[2] or 0),int(m[3]),int(m[4])] for m in re.finditer(r'^memory: (\S+)(?: count=(\d+))? live=(\d+) reserved=(\d+)',x.stderr,re.M)}
                with tempfile.NamedTemporaryFile('r') as t:
                    subprocess.run([cc]+fl+[f'-fconstexpr-report={t.name}',f],cwd=ROOT,capture_output=True)
                    r['oven']=None
                    for l in t:
                        try: j=json.loads(l)
                        except Exception: continue
                        if 'total' in j: r['oven']=j['total']
            with lock: fo.write(json.dumps(r)+'\n'); fo.flush()
    T=[threading.Thread(target=work) for _ in range(jobs)]
    [t.start() for t in T]; [t.join() for t in T]
if __name__=='__main__': main()
