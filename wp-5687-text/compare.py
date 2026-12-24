# compare.py BASE HEAD list out [extra flags]: per unit, one child at a time: IR (plain) and AST dump (facts on), diagnostics and exit code of BASE against HEAD;
# and HEAD to IR with the start-order check on, against HEAD without it.
import re,sys,os,subprocess,shlex,hashlib,resource,signal,collections
from concurrent.futures import ThreadPoolExecutor
def pmap(f,items,n):
    items=list(items)
    with ThreadPoolExecutor(n) as ex: yield from zip(items,ex.map(f,items))
A,B,L,O=sys.argv[1:5]; X=sys.argv[5:]
def N(b):
    b=b.replace(b'/wp-5687-base/',b'/wp-5687/')
    b=re.sub(rb'kiln (\d+\.\d+\.\d+) \([0-9a-f]{9,40}\)',rb'kiln \1 (V)',b)
    b=re.sub(rb'/tmp/([\w.-]+)-[0-9a-f]{6}\.(ii|sh|i|c|cpp)',rb'/tmp/\1-T.\2',b)
    return re.sub(rb'rel-[\w]+/kiln',b'REL/kiln',b)
def run(b,args,env={},t=300):
    e={k:v for k,v in os.environ.items() if not k.startswith('KILN') and k!='MAKEFLAGS'}; e.update(env)
    def pre(): resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.setsid()
    p=subprocess.Popen(['kiln++']+args,executable=b,env=e,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,preexec_fn=pre)
    try: o,er=p.communicate(timeout=t); er=N(er); return p.returncode,hashlib.sha1(N(o)).hexdigest(),hashlib.sha1(er).hexdigest(),er
    except subprocess.TimeoutExpired: os.killpg(p.pid,signal.SIGKILL); p.communicate(); return 'TIMEOUT',0,0,b''
bad=lambda z: z[0]=='TIMEOUT' or z[0]<0
def cmp(x,y): return 'missing' if bad(x) or bad(y) else 'DIFF' if x[:3]!=y[:3] else ('same' if x[0]==0 else 'same-error')
def one(l):
    n,a=l; a=shlex.split(a)+X
    ir=[x for x in a if x!='-fsyntax-only']+['-S','-emit-llvm','-o','-']; du=a+(['-fsyntax-only'] if '-fsyntax-only' not in a else [])+['-fkiln-static-init-facts','-fdump-ast']
    b0,h0=run(A,ir),run(B,ir); h1=run(B,ir,{'KILN_STATIC_INIT_FACTS':'1'}); d0,d1=run(A,du),run(B,du)
    k=cmp(h0,h1); k='ORDER' if b'start order check' in h1[3] else k
    r=[('ir',cmp(b0,h0),b0,h0),('check',k,h0,h1),('dump',cmp(d0,d1),d0,d1)]
    pre=sum(b'cannot read the predefined macros' in z[3] for z in (b0,h0,h1,d0,d1))
    return r,pre
rows=[l.rstrip('\n').split('\t')[:2] for l in open(L)]; c=collections.Counter()
with open(O,'w') as f:
    for (n,_),(r,pre) in pmap(one,rows,int(os.environ.get('W','4'))):
        c['predefined']+=pre
        for kind,k,x,y in r:
            c[kind+' '+k]+=1
            if k in('DIFF','missing','ORDER'): f.write(f'{n}\t{kind}\t{k}\t{x[0]}\t{y[0]}\t{y[3][:300]!r}\n'); f.flush()
print(dict(sorted(c.items())))
