import re,sys,collections
# self cost per fn from a callgrind file
def load(p):
    names={}; c=collections.Counter(); fn=None; skip=False
    for l in open(p,errors='replace'):
        m=re.match(r'(c?fn)=\((\d+)\)(?: (.*))?',l)
        if m:
            if m[3]: names[m[2]]=m[3].strip()
            if m[1]=='fn': fn=m[2]
            continue
        if l.startswith('calls='): skip=True; continue
        m=re.match(r'^([+\-*]?\d*|\*)\s+(\d+)$',l.strip()) if l[:1] in '+-*0123456789' else None
        if m:
            if skip: skip=False
            else: c[re.sub(r"'\d+$",'',names.get(fn,'?'))]+=int(m[2])
    return c
a,b=load(sys.argv[1]),load(sys.argv[2]); print(sum(a.values()),sum(b.values()))
d=sorted(((b[k]-a[k],k,a[k],b[k]) for k in a.keys()|b.keys()),key=lambda x:-abs(x[0]))
for x in d[:22]: print(x[0],x[1][:150],x[2],x[3])
