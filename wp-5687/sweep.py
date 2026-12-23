# sweep.py BIN list outdir : option vs in-place vs ineot vs trace vs copy; derived order vs emitted order
import sys,os,subprocess,shlex,concurrent.futures as cf,resource,json,signal
B,L,O=sys.argv[1:4]; os.makedirs(O,exist_ok=True)
MODES=os.environ.get('MODES','trace copy').split()
LIM=int(sys.argv[4]) if len(sys.argv)>4 else 0
def run(args,env,t=60):
    e=dict(os.environ); e.update(env)
    def pre():
        os.nice(15); resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.setsid()
    p=subprocess.Popen([B]+args,env=e,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,preexec_fn=pre)
    try: o,er=p.communicate(timeout=t); return p.returncode,o,er
    except subprocess.TimeoutExpired:
        os.killpg(p.pid,signal.SIGKILL); p.communicate(); return 'TIMEOUT',b'',b''
def rd(p):
    try:
        s=open(p,errors='replace').read(); os.unlink(p); return s
    except OSError: return None
def one(ix):
    i,(name,args)=ix; a=shlex.split(args); t=f'{O}/t{i}'; r={'name':name}
    def fe(mode,flags=()):
        rc,o,er=run(a+list(flags),{'KILN_PROTO':mode,'KILN_PROTO_OUT':t+mode, **({'KILN_PROTO_ORDER':t+'.ord'} if mode=='opt' else {})})
        s=rd(t+mode); h,_,b=(s or '').partition('---\n'); return rc,s is not None,h,b,er
    rc,ok,h,b,er=fe('opt',['-fkiln-static-init-facts']); r['rc']=rc
    if not ok: r['none']=1; r['err']=er[:200].decode(errors='replace'); return r
    r['head']=h; r['n']=b.count('\n'); ords=rd(t+'.ord')
    for m in MODES:
        rc2,ok2,h2,b2,er2=fe(m); r[m]={'rc':rc2,'ok':ok2,'same':b2==b,'head':h2,'diag':er2==er}
        if ok2 and b2!=b: r[m]['a']=b[:3000]; r[m]['b']=b2[:3000]
    for s in('before.ast','after.ast','before.tables','after.tables'):
        x=rd(t+'trace.'+s)
        if x is not None: r.setdefault('tr',{})[s]=x[:0]; open(f'{O}/tr{i}.{s}','w').write(x)
    if os.environ.get('CG') and r['rc']==0 and 'errors=0' in h:
        ca=[x for x in a if x!='-fsyntax-only']+['-S','-emit-llvm','-w','-o','/dev/null']
        rc3,_,er3=run(ca,{'KILN_PROTO_CG':t+'.cg'}); cg=rd(t+'.cg'); r['cgrc']=rc3
        if cg is not None: r['cg']=cg; r['ord']=ords
    return r
rows=[l.rstrip('\n').split('\t')[:2] for l in open(L)]
if LIM: rows=rows[::max(1,len(rows)//LIM)]
with cf.ThreadPoolExecutor(8) as ex, open(O+'/out.jsonl','w') as f:
    for r in ex.map(one,enumerate(rows)): f.write(json.dumps(r)+'\n')
print('done',len(rows))
