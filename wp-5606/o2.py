import subprocess,tempfile,concurrent.futures as cf
T=open('$B/worktrees/wp-5606/crates/kiln_driver/tests/late_definition_locals/programs.txt').read()
P=[(b.split('\n',1)[0].split(),b.split('\n',1)[1]) for b in T.split('\n==== ')[1:]]
def one(p):
    h,s=p; r=[]
    with tempfile.TemporaryDirectory() as d:
        open(d+'/t.cpp','w').write(s)
        for c in ('clang++-22','clang++-19'):
            for o in ('-O0','-O2'):
                q=subprocess.run([c,'-std=c++20','-w',o,d+'/t.cpp','-o',d+'/a'],capture_output=True)
                r.append('reject' if q.returncode else str(subprocess.run([d+'/a']).returncode))
    return h[0],h[1],r
with cf.ThreadPoolExecutor(8) as ex:
    for n,a,r in ex.map(one,P):
        if set(r)!={a}: print(n,a,r)
