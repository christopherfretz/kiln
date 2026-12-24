# trivcmp.py BIN list out [flags]: call against option per unit, count of trivially constructed rows by form
import sys,os,subprocess,shlex,resource,signal,collections,ast,re
from concurrent.futures import ThreadPoolExecutor
def pmap(f,items,n):
    items=list(items)
    with ThreadPoolExecutor(n) as ex: yield from zip(items,ex.map(f,items))
B,L,O=sys.argv[1:4]; X=sys.argv[4:]
def one(l):
    a=[x for x in shlex.split(l[1]) if x!='-fsyntax-only']; e={k:v for k,v in os.environ.items() if not k.startswith('KILN') and k!='MAKEFLAGS'}
    def pre(): resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.setsid()
    p=subprocess.Popen([B,'-fsyntax-only']+a+X,env=e,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,preexec_fn=pre)
    try: o,_=p.communicate(timeout=300); return p.returncode,o.decode(errors='replace').strip().split('\n')[-1]
    except subprocess.TimeoutExpired: os.killpg(p.pid,signal.SIGKILL); p.communicate(); return 'TIMEOUT',''
c=collections.Counter(); v=collections.Counter(); u=collections.Counter()
with open(O,'w') as f:
    for (n,_),(rc,o) in pmap(one,[l.rstrip('\n').split('\t')[:2] for l in open(L)],4):
        k=(o.split('\t')+['',''])[:3]; key=k[0]+' '+k[1] if rc==0 else f'rc {rc}'; c[key]+=1
        for form,m in re.findall(r'"([^"]+)": (\d+)',k[2]): v[form]+=int(m); u[form]+=1
        if rc or not o.startswith('EQUAL') or '": ' in o: f.write(f'{n}\t{rc}\t{o}\n'); f.flush()
print(dict(c)); [print(form,v[form],'variables in',u[form],'units') for form in sorted(v)]
