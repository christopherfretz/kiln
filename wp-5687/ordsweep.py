# ordsweep.py BIN list out: every unit to IR with the start-order check on; reports check errors and new failures against BIN without it
import sys,os,subprocess,shlex,concurrent.futures as cf,resource,signal,re
B,L,O=sys.argv[1:4]; X=sys.argv[4:]
def run(args,env,t=120):
    e={k:v for k,v in os.environ.items() if not k.startswith('KILN')}; e.update(env)
    def pre(): os.nice(15); resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.setsid()
    p=subprocess.Popen([B]+args,env=e,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,preexec_fn=pre)
    try: _,er=p.communicate(timeout=t); return p.returncode,er.decode(errors='replace')
    except subprocess.TimeoutExpired: os.killpg(p.pid,signal.SIGKILL); p.communicate(); return 'TIMEOUT',''
def one(l):
    n,a=l; a=[x for x in shlex.split(a) if x!='-fsyntax-only']+X+['-S','-emit-llvm','-o','/dev/null']
    rc,er=run(a,{'KILN_STATIC_INIT_FACTS':'1'})
    if rc==0: return n,'ok',''
    rc0,er0=run(a,{})
    if 'start order check' in er: return n,'ORDER',er
    return (n,'fails-both','') if rc0==rc and er0==er else (n,f'DIFF {rc0} {rc}',er)
rows=[l.rstrip('\n').split('\t')[:2] for l in open(L)]
c={}
with cf.ThreadPoolExecutor(8) as ex, open(O,'w') as f:
    for n,k,er in ex.map(one,rows):
        c[k]=c.get(k,0)+1
        if k not in('ok','fails-both'): f.write(f'{n}\t{k}\t{er[:400]!r}\n'); f.flush()
print(c)
