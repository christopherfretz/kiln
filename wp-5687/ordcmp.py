# ordcmp.py BIN list outdir stride : order derived from the finished unit vs the order code generation emits
import sys,os,subprocess,shlex,concurrent.futures as cf,resource,json,signal,collections
B,L,O,S=sys.argv[1],sys.argv[2],sys.argv[3],int(sys.argv[4]); os.makedirs(O,exist_ok=True)
def run(a,env):
    e=dict(os.environ); e.update(env)
    def pre(): os.nice(15); resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.setsid()
    p=subprocess.Popen([B]+a,env=e,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,preexec_fn=pre)
    try: p.communicate(timeout=90); return p.returncode
    except subprocess.TimeoutExpired: os.killpg(p.pid,signal.SIGKILL); p.wait(); return 'T'
def rd(p):
    try: s=open(p,errors='replace').read(); os.unlink(p); return [l.split(' ') for l in s.splitlines()]
    except OSError: return None
def one(ix):
    i,(n,a)=ix; a=shlex.split(a); t=f'{O}/c{i}'
    rc=run(a+['-fkiln-static-init-facts'],{'KILN_PROTO':'opt','KILN_PROTO_OUT':t+'.p','KILN_PROTO_ORDER':t+'.o'})
    d=rd(t+'.o'); rd(t+'.p')
    if rc!=0 or d is None: return n,'skip-fe',None
    rc=run([x for x in a if x!='-fsyntax-only']+['-S','-emit-llvm','-o','/dev/null'],{'KILN_PROTO_CG':t+'.g'}); g=rd(t+'.g')
    if rc!=0 or g is None: return n,'skip-cg',None
    g=[x for x in g if x[0] in 'UO']   # priorities and thread_local apart
    if not g: return n,'nothing-emitted',None
    res=[]
    for k in 'UO':
        e=[x[3] for x in g if x[0]==k]; w=[x[2] for x in d if x[0]==k]
        ws=set(w); miss=[x for x in e if x not in ws]; pos={x:i for i,x in enumerate(w)}
        q=[pos[x] for x in e if x in pos]
        run_=[x[2] for x in d if x[0]==k and not x[3] in('Constant/Some(Trivial)','Constant/Some(Constant)','EarlyStatic/Some(Trivial)')]
        res.append((k,len(e),miss,q==sorted(q),[x for x in run_ if x not in set(e)], [ (x[2],x[3]) for x in d if x[0]==k and x[2] in set(e) and x[2] not in set(run_)]))
    return n,'cmp',res
rows=[l.rstrip('\n').split('\t')[:2] for l in open(L)][::S]
c=collections.Counter(); bad=[]
with cf.ThreadPoolExecutor(8) as ex:
    for n,s,r in ex.map(one,enumerate(rows)):
        c[s]+=1
        if r:
            v=c
            miss=any(x[2] for x in r); ord_=all(x[3] for x in r); ex_=any(x[4] for x in r); fc=any(x[5] for x in r)
            c['unit order '+('ok' if ord_ else 'BAD')+(' missing' if miss else '')]+=1
            c['vars emitted']+=sum(x[1] for x in r); c['vars missing']+=sum(len(x[2]) for x in r); c['derived but not emitted']+=sum(len(x[4]) for x in r); c['emitted though fact says static']+=sum(len(x[5]) for x in r)
            if max(x[1] for x in r)>1: c['units with 2+ in one group']+=1
            if miss or not ord_ or fc: bad.append((n,r))
print(dict(c)); json.dump(bad,open(O+'/bad.json','w'),indent=0)
for b in bad[:25]: print(str(b)[:400])
