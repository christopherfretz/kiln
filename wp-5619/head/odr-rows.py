#!/usr/bin/env python3
# odr-rows.py <old kiln++> <new kiln++> <pattern> [prefix of a path under tests/conformance]: the -fkiln-dump-odr-uses
# output of every conformance test whose text matches the pattern, old vs new, line by line.
import sys, os, re, subprocess, shlex, difflib
from concurrent.futures import ThreadPoolExecutor
O,N=sys.argv[1:3]; PAT=re.compile(sys.argv[3]); R='$B/worktrees/wp-5619'; W=R+'/tests/conformance'
SUB={'%{gcc_toolchain}':'$B/gcc16/usr/local','%{libcxx_modules}':'/usr/lib/llvm-22/share/libc++/v1'}
fs=sorted(os.path.join(d,f) for d,_,x in os.walk(W) for f in x if f.endswith('.cpp'))
fs=[f for f in fs if PAT.search(open(f,errors='replace').read())]
def run(k,f,mut=''):
    std='c++26'; a=[]
    for l in open(f,errors='replace'):
        m=re.match(r'\s*//@ (std|args|module):\s*(.*)',l)
        if not m: continue
        g,v=m.groups()
        for x,y in [*SUB.items(),('%{test_dir}',os.path.relpath(os.path.dirname(f),R))]: v=v.replace(x,y)
        if g=='std': std=v.split()[0]
        elif g=='args': a+=shlex.split(v)
        else:
            n,_,p=v.strip().partition('='); a.append(f'-fmodule-file={n}='+os.path.join(os.path.dirname(f),p))
    r=subprocess.run([k,'-std='+std,*a,'-w','-fsyntax-only','-fkiln-dump-odr-uses',f],cwd=R,env=dict(os.environ,KILN_VERIFY_ODR_USES='1',KILN_VERIFY_HELD_VARS='0',MUTD='1',MUT=mut),stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=1500)
    return r.returncode,r.stdout.decode(errors='replace').splitlines(),r.stderr.decode(errors='replace')
def one(f): return f,run(O,f,'F4all'),run(N,f)
gone={}; added=[]; n=diff=rows=bad=0
with ThreadPoolExecutor(6) as ex:
    for f,o,w in ex.map(one,fs):
        n+=1; rows+=len(w[1])
        if o[0]!=w[0] or o[2]!=w[2]: bad+=1; print('RC/STDERR',f,o[0],w[0],w[2][:300])
        if 'VERIFY_ODR' in w[2]: print('V',f,w[2][:300])
        d=[l for l in difflib.unified_diff(o[1],w[1],lineterm='',n=0) if l[0] in '+-' and l[:3] not in('+++','---')]
        diff+=bool(d)
        # one retired variable's row by its id: state/kinds/witness gone, nothing else changed
        for l in d:
            k='retired' if ' synth init=false' in l else 'OTHER'
            gone[(k,l[0],' '.join(l[1:].split()[1:3]))]=gone.get((k,l[0],' '.join(l[1:].split()[1:3])),0)+1
            if k=='OTHER': print(os.path.relpath(f,W),l[:240])
print(f'files={n} rows={rows} files-that-differ={diff} rc-or-stderr-differs={bad}')
for k,v in sorted(gone.items()): print(v,*k)
