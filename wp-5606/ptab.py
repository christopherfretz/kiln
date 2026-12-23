import sys,subprocess,tempfile,os,concurrent.futures as cf
K=sys.argv[1]; extra=sys.argv[2:]
T=open('$B/worktrees/wp-5606/crates/kiln_driver/tests/late_definition_locals/programs.txt').read()
P=[]
for b in T.split('\n==== ')[1:]:
    h,s=b.split('\n',1); h=h.split(); P.append((h[0],h[1],h[3] if len(h)>2 else h[1],s))
pick=lambda x,m: x.split('/')[-1 if '-O2' in m else 0]
def one(a):
    (n,o,w,s),m=a
    with tempfile.TemporaryDirectory() as d:
        open(d+'/t.cpp','w').write(s)
        r=subprocess.run([K,'--target=x86_64-unknown-linux-gnu','-std=c++20','-w',*m,*extra,d+'/t.cpp','-o',d+'/a'],capture_output=True,text=True)
        if r.returncode: g='reject' if 'error: ' in r.stderr and 'panicked' not in r.stderr else 'CRASH '+r.stderr[-300:]
        else: g=str(subprocess.run([d+'/a']).returncode)
    return n,m,pick(o,m),pick(w,m),g
J=[(p,m) for p in P for m in (['-fclang-compat=22','-O0'],['-fclang-compat=19','-O0'],['-fclang-compat=22','-O2'],['-fclang-compat=19','-O2'])]
ok=0; oracle=0
with cf.ThreadPoolExecutor(8) as ex:
    for n,m,o,w,g in ex.map(one,J):
        oracle+= g==o
        if g==w: ok+=1
        else: print('WRONG',n,m,'got',g,'want',w,'oracle',o)
print(len(J),'runs',ok,'as wanted',oracle,'== oracle')
