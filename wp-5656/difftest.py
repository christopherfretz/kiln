#!/usr/bin/env python3
# difftest.py <old kiln++> <new kiln++> <workers> [modes] [level]: every test of the corpus under both compilers, the runner's std (c++26 / c17 unless
# `std:`), args and placeholders; `module:` and `pch:` prerequisites are built first with the same compiler.
import sys,os,re,subprocess,shlex,tempfile,concurrent.futures as cf
from collections import Counter
old,new,w=sys.argv[1],sys.argv[2],int(sys.argv[3]); LV=sys.argv[5] if len(sys.argv)>5 else '22'
root='$B/worktrees/wp-5656'
files=sorted(subprocess.check_output("find ${DIRS:-tests/conformance tests/differential tests/stress tests/codegen tests/c} \\( -name '*.cpp' -o -name '*.c' \\) -not -path '*/Inputs/*' 2>/dev/null",shell=True,cwd=root,text=True).split())
if os.environ.get('FROM'): files=[f for f in files if f>=os.environ['FROM']]
modes={'ir':['-S','-emit-llvm','-o','-'],'refs':['-fsyntax-only','-w','-fkiln-dump-written-refs'],
 'keys':['-fsyntax-only','-w','-fkiln-written-ref-keys','-fkiln-dump-written-refs'],
 'dumps':['-fsyntax-only','-w','-fkiln-dump-odr-uses','-fkiln-dump-decl-extents','-fkiln-dump-fn-names'],'ast':['-fsyntax-only','-w','-fdump-ast']}
if len(sys.argv)>4 and sys.argv[4]: modes={k:modes[k] for k in sys.argv[4].split(',')}
def run(b,a,t):
    try: p=subprocess.run(['prlimit','--as=8589934592',b]+a,cwd=root,capture_output=True,timeout=300)
    except subprocess.TimeoutExpired: return ('timeout',b'',b'')
    f=lambda s: s.replace(b'$B/worktrees/wp-5599/',b'$B/worktrees/wp-5656/').replace(os.path.dirname(b).encode(),b'K').replace(t.encode(),b'TMP')
    return (p.returncode,f(p.stdout),f(p.stderr))
def one(f):
    s=open(os.path.join(root,f),errors='replace').read(); d=os.path.join(root,os.path.dirname(f))
    sub=lambda y: y.replace('%{repo_root}',root).replace('%{resource_dir}',root+'/resource').replace('%{test_dir}',d).replace('%{gcc_toolchain}','$B/gcc16/usr/local').replace('%{libcxx_modules}','/usr/lib/llvm-22/share/libc++/v1')
    m=re.search(r'^//@ std: *(\S+)',s,re.M); a=['-x','c'] if f.endswith('.c') else []
    a.append('-std='+(m.group(1) if m else 'c17' if f.endswith('.c') else 'c++26'))
    for x in re.findall(r'^//@ args: *(.*)$',s,re.M):
        try: a+=[sub(y) for y in shlex.split(x)]
        except ValueError: pass
    if '--target' not in ' '.join(a): a.insert(0,'--target=x86_64-unknown-linux-gnu')
    a.insert(0,'-fclang-compat='+LV); pre=re.findall(r'^//@ (module|pch): *(.*)$',s,re.M); out=[]
    with tempfile.TemporaryDirectory(dir=os.environ['TMP5656']) as t:
        res=[]
        for i,b in enumerate((old,new)):
            q=f'{t}/{i}'; os.mkdir(q); ex=[]
            for j,(k,v) in enumerate(pre):
                if k=='module':
                    n,_,p=sub(v.strip()).partition('='); p=os.path.relpath(os.path.join(d,p),root); o=f'{q}/{j}.pcm'
                    run(b,a+ex+['--precompile',p,'-o',o],q); ex.append(f'-fmodule-file={n}={o}')
                else:
                    p=os.path.relpath(os.path.join(d,sub(v.strip())),root); o=f'{q}/{j}.pch'
                    run(b,a+['-x','c++-header',p,'-o',o],q); ex+=['-include-pch',o]
            res.append([run(b,a+ex+md+[f],q) if not('-o' in a and n=='ir') else (0,b'',b'') for n,md in modes.items()])
        for n,r1,r2 in zip(modes,*res):
            what=[x for x,y,z in zip(('rc','out','err'),r1,r2) if y!=z]
            out.append((n,(r1[0],r2[0]),what,f))
    return out
C=Counter(); BIG=[]
with cf.ThreadPoolExecutor(w) as ex:
    for r in ex.map(one,files):
        for n,rcs,wh,f in r:
            rc=rcs[0]
            miss=not all(z in (0,1,70) for z in rcs)
            if miss: print('MISSING',n,'rc',rcs,f,flush=True); C[n,'missing']+=1; continue
            C[n,'ok' if rc==0 else 'timeout' if rc=='timeout' else 'fails','DIFF' if wh else 'same']+=1
            if wh: print(n,'rc',rc,'+'.join(wh),f,flush=True)
print(len(files),'files level',LV)
for k in sorted(C): print(*k,C[k])
