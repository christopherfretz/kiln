import subprocess,re,sys
from collections import Counter
def load(b):
    C=Counter(); M=Counter()
    for l in subprocess.run(['llvm-nm-22','-S','--defined-only','--demangle',b],capture_output=True,text=True).stdout.splitlines():
        x=l.split(None,3)
        if len(x)<4 or x[2] not in 'tTwW': continue
        n=int(x[1],16); s=x[3]; m=re.search(r'\b(kiln_\w+|kiln|inkwell|llvm|clang|core|alloc|std|serde\w*|hashbrown)(?:\.\.|::)([\w]+)?',s)
        c=m[1] if m else 'other'; C[c]+=n
        m2=re.search(r'\b(kiln_\w+)(?:\.\.|::)(\w+)(?:(?:\.\.|::)(\w+))?',s)
        M[(m2[1]+'::'+m2[2]) if m2 else c]+=n
    return C,M
a,b=load(sys.argv[1]),load(sys.argv[2])
for i,n in((0,16),(1,45)):
    print('---'); d={k:b[i][k]-a[i][k] for k in set(a[i])|set(b[i])}; print('total',sum(a[i].values()),sum(b[i].values()))
    for k,v in sorted(d.items(),key=lambda x:-abs(x[1]))[:n]: print(k,a[i][k],b[i][k],f'{v:+}')
