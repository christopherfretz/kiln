import subprocess,glob,os,resource,re
R='$B/wp-5584-probes/c2n/kiln++'; M='$B/wp-5606-probes/bin/gpp/kiln++'
lim=lambda: resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
def r(a): 
    p=subprocess.run(a,capture_output=True,text=True,timeout=60,preexec_fn=lim,cwd='$B/wp-5606-probes/btw'); return p.returncode,p.stdout,p.stderr
tab={l.split(' | ')[0]:l.split(' | ')[1] for l in subprocess.check_output(['git','-C','$B/worktrees/wp-5606','show','7083bc482:crates/kiln_driver/tests/late_definition_init/table.txt'],text=True).splitlines() if ' | ' in l and l[0]!='#'}
# automatic variants of the local forms
os.makedirs('btw/a',exist_ok=True)
for f in glob.glob('btw/btw_*.cpp'):
    s=open(f).read(); t=s.replace('static const int v','const int v').replace('static int a','const int a').replace('static int v','const int v').replace('static const int &v','const int &v')
    if t!=s: open('btw/a/'+os.path.basename(f),'w').write(t)
n=bad=0
def norm(t): return '\n'.join(l for l in t.splitlines() if not re.match(r'(; ModuleID|source_filename|!.*producer)',l)).replace(R,'K').replace(M,'K')
for f in sorted(glob.glob('btw/*.cpp')):
    b=os.path.basename(f)[:-4]; src='$B/wp-5606-probes/'+f; n+=1; out=[]
    for o in('-O0','-O2'):
        c=r([M,'-std=c++20','-w',o,src,'-o',f'x_{b}']); e=r([f'./x_{b}'])[0] if c[0]==0 else 'rc%d'%c[0]; os.path.exists(f'btw/x_{b}') and os.unlink(f'btw/x_{b}')
        out.append(str(e)==tab[b])
        a,z=[r([k,'-std=c++20','-w',o,'-S','-emit-llvm',src,'-o','-']) for k in(M,R)]; out.append(a[0]==z[0]==0 and norm(a[1])==norm(z[1]))
    a,z=[r([k,'-std=c++20','-w','-fsyntax-only','-fkiln-static-init-facts','-fdump-ast',src]) for k in(M,R)]; out.append(a[0]==z[0] and norm(a[1]+a[2])==norm(z[1]+z[2]) and len(a[1]+a[2])>0)
    if not all(out): bad+=1; print(b,'exit0 ir0 exit2 ir2 facts',out)
print(n,'programs',bad,'with a difference')
for f in sorted(glob.glob('btw/a/*.cpp')):
    row=[]
    for nm,k in(('clang22','clang++-22'),('clang19','clang++-19'),('mine',M),('5584',R)):
        for o in('-O0','-O2'):
            c=r([k,'-std=c++20','-w',o,'$B/wp-5606-probes/'+f,'-o','ax']); row.append(f"{nm}{o}={r(['./ax'])[0] if c[0]==0 else 'rc%d'%c[0]}")
    print(os.path.basename(f),*row)
