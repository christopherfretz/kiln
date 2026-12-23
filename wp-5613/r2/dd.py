#!/usr/bin/python3 -I
"""dd.py <kiln++ arguments>: a compiler for `xtask test` that is $DD_HEAD, and that first compares the written-reference dump of every
compile it is asked for (the test's own arguments, directory and environment) between $DD_MAIN and $DD_HEAD: dump alone and keys + dump,
at levels 22 and 19 unless the arguments give one. Results: one line per comparison in $DD_OUT/log/<pid>, both texts where they differ."""
import sys,os,subprocess,hashlib,re
A=sys.argv[1:]; M,H,O=os.environ['DD_MAIN'],os.environ['DD_HEAD'],os.environ['DD_OUT']
SRC=re.compile(r'\.(c|cc|cpp|cppm|cxx|C|h|hpp|m|ii|i)$')
def plan():
    src=[a for a in A if SRC.search(a) and not a.startswith('-')]
    if not src or any(a in ('-E','-M','-MM','-cc1','--version','-v','-###') for a in A) or any(a.startswith('--analyze') for a in A): return None
    b=[]; i=0
    while i<len(A):
        a=A[i]
        if a in ('-o','-MF','-MT','-MQ'): i+=2; continue
        if a in ('-c','-S','-emit-llvm','-MD','-MMD','--precompile','-fsyntax-only','-emit-pch') or a.startswith('-o') and len(a)>2 or a.startswith('-fkiln-dump-written') or a.startswith('-fkiln-written-ref') or a.startswith('-fmodule-output'): i+=1; continue
        b.append(a); i+=1
    return src,b
p=plan()
if p:
    src,b=p; lv=[[]] if any(a.startswith('-fclang-compat') for a in b) else [['-fclang-compat=22'],['-fclang-compat=19']]
    name=os.environ.get('DD_NAME') or os.path.relpath(os.path.abspath(src[0]),os.environ['DD_ROOT'])
    key=hashlib.md5('\0'.join(b).encode()).hexdigest()[:10]; lines=[]
    def run(k,x):
        try:
            r=subprocess.run([k,*b,'-fsyntax-only',*x],stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=300); return r.returncode,r.stdout,r.stderr
        except subprocess.TimeoutExpired: return 'TIMEOUT',b'',b''
    for l in lv:
        for m,x in (('dump',['-fkiln-dump-written-refs']),('both',['-fkiln-dump-written-refs','-fkiln-written-ref-keys'])):
            r=run(M,l+x); h=run(H,l+x); tag=f'{name}\t{key}\t{"".join(l)[-2:] or "own"}\t{m}'
            st='same' if r==h else 'same-out' if r[:2]==h[:2] else 'DIFF'
            lines.append(f'{tag}\t{r[0]}\t{h[0]}\t{len(r[1])}\t{st}')
            if st!='same':
                d=f'{O}/diff/{name.replace("/","__")}.{key}.{"".join(l)[-2:] or "own"}.{m}'
                for s,t in (('main',r),('head',h)):
                    open(f'{d}.{s}','wb').write(t[1]); open(f'{d}.{s}.err','wb').write(t[2])
    with open(f'{O}/log/{os.getpid()}','a') as f: f.write('\n'.join(lines)+'\n')
os.execv(H,[H]+A)
