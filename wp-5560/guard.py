# each file with `^^`, before (release build, guard returns) and after (debug build, guard asserts); same args as corpus3
import subprocess,os,re,resource,collections
from concurrent.futures import ThreadPoolExecutor
P='$B/wp-5560-probes/';R='$B/worktrees/wp-5560/'; lim=lambda: resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
def one(f):
    s=open(R+f,errors='replace').read(8000).replace('%{gcc_toolchain}','$B/gcc16/usr/local').replace('%{test_dir}',os.path.dirname(f))
    fl=[x for m in re.finditer(r'^//@ *args: *(.*)',s,re.M) for x in m.group(1).split()]
    fl=[x for x in fl if not re.search(r'%\{|--target|^-o|^-c$|^-S$|^-E$|dump|written|-fsyntax|clang-compat|^-emit',x)]
    m=re.search(r'^//@ *std: *(\S+)',s,re.M); std=[] if any(x.startswith('-std') for x in fl) else ['-std='+(m.group(1).split(',')[0] if m else 'c++26')]
    r=[]
    for b in('rel','fin'):
        try: p=subprocess.run([P+'bin/'+b+'/kiln++','--target=x86_64-unknown-linux-gnu','-freflection','-fsyntax-only','-w','-fclang-compat=22','-fkiln-dump-written-refs',*std,*fl,f],cwd=R,capture_output=True,timeout=600,preexec_fn=lim); r.append((p.returncode,p.stdout,p.stderr))
        except subprocess.TimeoutExpired: r.append(('T',b'',b''))
    return f,r
L=open(P+'caret.txt').read().split()
C=collections.Counter()
with ThreadPoolExecutor(8) as ex:
    for f,(a,b) in ex.map(one,L):
        if a[0] not in(0,1) or b[0] not in(0,1): C['missing']+=1; print('MISSING',f,a[0],b[0],b[2][-200:]); continue
        k=('same' if a[0]==b[0] and a[1]==b[1] else 'DIFF'); C[k,a[0],b'^^' in a[1]]+=1
        if k=='DIFF': print(k,f,a[0],b[0],flush=True)
        if b'file not found' in b[2]: print('NOFILE',f)
print(len(L),dict(C)); print('done')
