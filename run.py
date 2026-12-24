import sys,os,subprocess,concurrent.futures as cf,hashlib,resource,re,pickle
from gen import *; from obj import summ
K='kiln++'; K=os.environ.get('KILN',K)
G16=''
def lim(): resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
def comps(c):
    x='c' if c else 'c++'
    std='-std=gnu17' if c else '-std=c++20'
    k=[K]+(['-x','c'] if c else [])
    cl=(lambda v:[('clang-' if c else 'clang++-')+v])
    g=(lambda v:[('gcc-' if c else 'g++-')+v])
    r={'k22':k+['-fclang-compat=22'],'c22':cl('22'),'k19':k+['-fclang-compat=19'],'c19':cl('19'),'g13':g('13'),'g14':g('14'),'g16':[G16+('gcc' if c else 'g++')]}
    return {n:v+[std] for n,v in r.items()}
def one(j):
    n,ext,c,cmd=j; src=f'g/{n}.{ext}'; o=f'/dev/shm/wp5903/{n}-{c}.o'
    try: p=subprocess.run(cmd+['-c',src,'-o',o]+([] if c[0] in 'kc' else ['-w']),capture_output=True,text=True,timeout=60,preexec_fn=lim)
    except subprocess.TimeoutExpired: return (n,c),('TIMEOUT','')
    err=p.stderr
    if p.returncode<0 or 'panicked' in err or 'cannot read the predefined' in err: return (n,c),(f'CRASH{p.returncode}',err)
    if p.returncode: return (n,c),('rej',err)
    s=summ(o); os.remove(o); return (n,c),(s,err)
def main(out,progs):
    os.makedirs('/dev/shm/wp5903',exist_ok=True); jobs=[]
    for n,ext,t in progs:
        open(f'g/{n}.{ext}','w').write(t)
        for c,cmd in comps(ext=='c').items(): jobs.append((n,ext,c,cmd))
    with cf.ThreadPoolExecutor(6) as ex: R=dict(ex.map(one,jobs))
    pickle.dump(([(n,e) for n,e,_ in progs],R),open(out,'wb')); print(len(progs),'programs',len(jobs),'runs')
def progs(lang,kinds=('fn','var'),attrs=None):
    r=[]
    for kind in kinds:
        for a in (attrs or (FA if kind=='fn' else VA)):
            if a not in (FA if kind=='fn' else VA): continue
            for o in ORD:
                for p in POS:
                    t=text(kind,a,o.replace('X',p),lang=='c')
                    if t: r.append((f'{lang}.{kind}.{a}.{o.replace("X",p)}','c' if lang=='c' else 'cpp',t))
    return r
def sprogs(): return [(f'sp.fn.{a}.{o.replace("X-",p+"-") if o.startswith("T") and "-X-" in o else o[:-1]+p}','cpp',stext(a,o.replace('-X-','-'+p+'-') if '-X-' in o else o[:-1]+p)) for a in FA for o in SORD for p in SPOS]
if __name__=='__main__':
    P=sprogs() if sys.argv[1]=='sp' else progs(sys.argv[1]); 
    if len(sys.argv)>3: P=[p for p in P if re.search(sys.argv[3],p[0])]
    main(sys.argv[2],P)
