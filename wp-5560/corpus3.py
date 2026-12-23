#!/usr/bin/env python3
# corpus3.py <kiln> <outdir> <keys 0|1>: like corpus.py for the tests whose args hold a %{...} (toolchain, test directory), with it expanded
import subprocess,sys,os,re,hashlib,resource
from concurrent.futures import ThreadPoolExecutor
K,O,keys=sys.argv[1],sys.argv[2],sys.argv[3]=='1'
R='$B/worktrees/wp-5560/'; os.makedirs(O,exist_ok=True)
env=dict(os.environ); env.pop('KILN_VERIFY_WRITTEN_REFS',None)
lim=lambda: resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
def one(f):
    s=open(R+f,errors='replace').read(8000)
    s=s.replace('%{gcc_toolchain}','$B/gcc16/usr/local').replace('%{test_dir}',os.path.dirname(f))
    fl=[x for m in re.finditer(r'^//@ *args: *(.*)',s,re.M) for x in m.group(1).split()]
    fl=[x for x in fl if not re.search(r'%\{|--target|^-o|^-c$|^-S$|^-E$|dump|written|-fsyntax|clang-compat|^-emit',x)]
    m=re.search(r'^//@ *std: *(\S+)',s,re.M); std=[] if any(x.startswith('-std') for x in fl) else ['-std='+(m.group(1).split(',')[0] if m else 'c++26')]
    n=hashlib.md5(f.encode()).hexdigest()[:16]
    a=[K,'--target=x86_64-unknown-linux-gnu','-fsyntax-only','-w','-fclang-compat=22',*(['-fkiln-written-ref-keys'] if keys else []),'-fkiln-dump-written-refs',*std,*fl,f]
    try: p=subprocess.run(a,cwd=R,capture_output=True,timeout=400,env=env,preexec_fn=lim)
    except subprocess.TimeoutExpired: return f'{n}\t{f}\tTIMEOUT'
    open(f'{O}/{n}.dump','wb').write(p.stdout); open(f'{O}/{n}.err','wb').write(p.stderr)
    return f'{n}\t{f}\t{p.returncode}'
L=subprocess.run(['git','ls-tree','-r','--name-only','301d44dbb','tests/conformance'],cwd=R,capture_output=True,text=True).stdout.split()
L=[f for f in L if f.endswith(('.cpp','.cppm','.cc','.c','.C')) and '/Inputs/' not in f and '%{' in open(R+f,errors='replace').read()]
with ThreadPoolExecutor(8) as ex: open(f'{O}/index.tsv','w').write('\n'.join(ex.map(one,L))+'\n')
print(len(L))
