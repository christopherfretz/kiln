import re,sys,collections
f=sys.argv[1]; pats=sys.argv[2:]
names={}
def nm(s):
    m=re.match(r'\((\d+)\)(?: (.*))?$',s)
    if m[2]: names[m[1]]=m[2]
    return names[m[1]]
cur=None; inc=collections.Counter(); calls=collections.Counter(); selfc=collections.Counter(); cal=None; pend=None
for l in open(f):
    l=l.rstrip('\n')
    if l.startswith('fn='): cur=nm(l[3:]); continue
    if l.startswith('cfn='): cal=nm(l[4:]); continue
    if l.startswith('calls='): pend=int(l[6:].split()[0]); continue
    if l and (l[0].isdigit() or l[0] in '+-*'):
        c=int(l.split()[-1])
        if pend is not None: inc[cur,cal]+=c; calls[cur,cal]+=pend; pend=None
        else: selfc[cur]+=c
for p in pats:
    for k in {k for k in selfc if p in k}:
        print('==',k,'self',selfc[k])
        for (a,b),c in sorted(inc.items(),key=lambda x:-x[1])[:]:
            if a==k and c>20000: print('   ',c,calls[a,b],b)
