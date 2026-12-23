import sys,glob,os,re,collections
sys.argv.append(''); D=sys.argv[1]
key=re.compile(r'^keys  key=(.*) rows=(\d+) unaccounted=(\S+)(.*) cert=(\d)$')
def ks(f): return {m[1]:(m[2],m[3],m[4].strip(),m[5]) for l in open(f,errors='replace') if (m:=key.match(l.rstrip('\n')))}
tot=collections.Counter()
for a in sorted(glob.glob(D+'/*.both.A')):
    x=ks(a); y=ks(a[:-1]+'B'); n=os.path.basename(a)[18:-7]
    for k in sorted(set(x)|set(y)):
        if x.get(k)!=y.get(k):
            t='added' if k not in x else 'removed' if k not in y else 'changed'; tot[t]+=1
            print(n,t,k[:120],x.get(k),'->',y.get(k))
    A=collections.Counter(re.sub(r'^keys  key=.* (rows|place|root\[\d+\]|fail|delegation|discarded-only|unaccounted[\w-]*)=.*',r'keys \1',l.rstrip()) if l.startswith('keys') else l[:9] for l in open(a,errors='replace'))
    B=collections.Counter(re.sub(r'^keys  key=.* (rows|place|root\[\d+\]|fail|delegation|discarded-only|unaccounted[\w-]*)=.*',r'keys \1',l.rstrip()) if l.startswith('keys') else l[:9] for l in open(a[:-1]+'B',errors='replace'))
    d={k:B[k]-A[k] for k in set(A)|set(B) if A[k]!=B[k]}
    if d: print('   ',n,d)
print(tot)
