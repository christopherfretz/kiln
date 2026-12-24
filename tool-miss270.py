import sys,re
src=open('PROBES/undef.py').read(); sys.argv=['x','PROBES/u-again','llvm20']
exec(src[:src.index('def full(')])
def rows(a):
    r=subprocess.run(['PROBES/emit_rows','-w','-fsyntax-only','-fkiln-static-init-facts',*a],capture_output=True,text=True,timeout=600,preexec_fn=pre).stdout
    m={}
    for l in r.splitlines():
        x=l.split('\t')
        if x[0]=='row' and x[1]!='asm':
            for s in x[2].split(' '): m.setdefault(s.lstrip('\x01'),[]).append((x[1],x[3],'unit-used' in x[5]))
    return m
C=collections.Counter(); EX=collections.defaultdict(set); out=open('PROBES/miss270.txt','w')
for u in U:
    n,r,e=one(u); print(n,e) if r is None else None; o=ir(u[1]); un=[l.split('\t') for l in r.stdout.splitlines() if l.startswith('undef\t')]
    names={s for x in un for s in x[4].split(' ')}; R=rows(u[1])
    for s in sorted(o):
        if s in names: k='has an entry (a)'
        elif s.startswith('llvm.'): k='LLVM intrinsic'
        else: k=' + '.join(sorted({f'{a} {b}{" used" if c else " NOT marked used"}' for a,b,c in R.get(s,[])})) or 'NO ROW'
        C[k]+=1; EX[k].add(s); out.write(f'{n}\t{k}\t{s}\n')
for k,v in C.most_common(): print(v,len(EX[k]),k,sorted(EX[k])[:12],sep='\t')
