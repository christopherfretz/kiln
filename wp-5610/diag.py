# diag.py <std> <a> <b> [rowsfile] : rows whose diagnostics (line:col sev text) differ
import re,sys
P='$B/wp-5610-probes/out/'
def d(l,n):
    r=[]
    for x in open(f'{P}{l}.{std}/{n}.log',errors='replace'):
        m=re.match(r'\S*?\.cpp:(\d+:\d+: .*)',x) or re.match(r'\S+/(compare\S*:\d+:\d+: .*)',x)
        if m: r.append(m[1].rstrip())
    return r
std,a,b=sys.argv[1:4]; f=sys.argv[4] if len(sys.argv)>4 else 'rowsd.txt'
k=0
for l in open('$B/wp-5610-probes/'+f):
    n=l.split()[1]; x,y=d(a,n),d(b,n)
    if x!=y:
        k+=1; print('##',n)
        for t in x:
            if t not in y: print('  -',a,t)
        for t in y:
            if t not in x: print('  +',b,t)
print(k,'rows differ')
