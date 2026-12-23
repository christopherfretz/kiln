import os,re,sys,subprocess,json,threading,queue,hashlib,signal
R='$B/worktrees/wp-5609/tests/conformance'; X='$B/bin/x1-toggles/kiln++'
KN=[('ctl2',{})]+[(f'X{k}',{'KILN_X':str(k)}) for k in (1,128,2,4,8,16,32,64,256,1024)]+[('cold',{'KILN_XC':'friend_spec_locs,friend_bindings,shadow_using,using_shadows,unresolved_found,decl_qualifier,trait_rhs_loc'})]
F=[]
for d,_,fs in os.walk(R):
    if 'written_refs' in d or 'module' in d: continue
    for f in sorted(fs):
        if not f.endswith('.cpp'): continue
        p=d+'/'+f; t=open(p,errors='replace').read()
        m=re.search(r'^//@ std:? *(\S+)',t,re.M); std=(m[1].split(',')[0] if m else 'c++26')
        if not std.startswith('c++'): std='c++'+std if std[0].isdigit() else 'c++26'
        a=' '.join(x for x in re.findall(r'^//@ args:? *(.*)$',t,re.M)).split()
        if '%' in ' '.join(a) or '-o' in a or '-c' in a: continue
        tool=bool(re.search(r'^//@ (written-refs|odr-uses|pp-record|ast-filter|decl-extents|fn-names)',t,re.M)) or 'dump' in ' '.join(a)
        F.append((p,['-std='+std]+a,tool))
q=queue.Queue(); [q.put(f) for f in F]; lk=threading.Lock(); D=[]; n=[0,0]
def run(p,fl,env):
    e=dict(os.environ); e.update(env)
    try: r=subprocess.run([X]+fl+['-S','-emit-llvm','-O0','-o','-',p],cwd=os.path.dirname(p),env=e,stdin=subprocess.DEVNULL,capture_output=True,timeout=60)
    except subprocess.TimeoutExpired: return 'TO'
    return (r.returncode,r.stdout,r.stderr)
def w():
    while True:
        try: p,fl,tool=q.get_nowait()
        except queue.Empty: return
        c=run(p,fl,{})
        for k,e in KN:
            r=run(p,fl,e)
            if r!=c:
                what=[] if r!='TO' and c!='TO' else ['timeout']
                if not what:
                    if r[0]!=c[0]: what.append('exit')
                    if r[1]!=c[1]: what.append('ir')
                    if r[2]!=c[2]:
                        la,lb=c[2].decode(errors='replace').splitlines(),r[2].decode(errors='replace').splitlines()
                        strip=lambda L:[re.sub(r':\d+:\d+:','::',x) for x in L if re.search(r':\d+:\d+: (error|warning|note)',x)]
                        what.append('diag-loc' if strip(la)==strip(lb) else 'diag-text')
                        i=next((i for i,(a,b) in enumerate(zip(la,lb)) if a!=b),0); what.append((la[i:i+1],lb[i:i+1]))
                with lk: D.append((k,p[len(R)+1:],tool,what))
        with lk:
            n[0]+=1
T=[threading.Thread(target=w) for _ in range(int(sys.argv[1]))]; [t.start() for t in T]; [t.join() for t in T]
json.dump(D,open('data/outcmp.json','w')); print(len(F),'files',sum(f[2] for f in F),'tooling')
from collections import Counter
for (k,t,w),c in sorted(Counter((k,t,str([x for x in wh if isinstance(x,str)])) for k,p,t,wh in D).items()): print(k,'tooling' if t else 'ordinary',w,c)
