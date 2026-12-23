import sys,collections,re,subprocess,os,json,functools
# blame.py stk total(M) top [mode]: attribute samples to the first-parent merge that introduced the deepest post-B0 line in the stack
R='$B/worktrees/wp-5609'; B0='4bfd999da6'
f,T,top=sys.argv[1],float(sys.argv[2]),int(sys.argv[3])
g=lambda *a:subprocess.run(['git','-C',R]+list(a),capture_output=True,text=True).stdout
new=set(g('rev-list',f'{B0}..HEAD').split())
cf='data/blame.json'; C=json.load(open(cf)) if os.path.exists(cf) else {}
def bl(p):
    if p not in C:
        C[p]=[l.split(' ')[0].lstrip('^') for l in g('blame','-s','-l','HEAD','--','crates/'+p).splitlines()]
    return C[p]
# commit -> first-parent merge
mf='data/fp.json'
if os.path.exists(mf): M=json.load(open(mf))
else:
    M={}
    for l in g('log','--first-parent','--reverse','--format=%H\t%cs\t%s',f'{B0}..HEAD').splitlines():
        h,d,s=l.split('\t',2); b=g('log','-1','--format=%b',h).strip().split('\n')[0]
        for c in g('rev-list',f'{h}^1..{h}').split(): M.setdefault(c,[h[:10],d,(s+' | '+b)[:150]])
    json.dump(M,open(mf,'w'))
self_,deep=collections.Counter(),collections.Counter(); ex=collections.defaultdict(collections.Counter); t=0; nk=0
for l in open(f):
    t+=1; first=True; hit=None
    for y in l.rstrip('\n').split(';'):
        fn,_,loc=y.partition('@'); m=re.match(r'(kiln_\w+/.*\.rs):(\d+)',loc)
        if not m: continue
        b=bl(m[1]); n=int(m[2]); c=b[n-1] if 0<n<=len(b) else None
        if c in new:
            k=tuple(M.get(c,['?',c[:10],'?'])); 
            if first: self_[k]+=1
            if hit is None: hit=k; ex[k][fn.split('::')[-1]+'@'+loc]+=1
        first=False
        if hit: break
    if hit: deep[hit]+=1
    else: nk+=1
json.dump(C,open(cf,'w'))
print(f,'samples',t,'no post-B0 line anywhere: %.0fM'%(nk*T/t))
for k,n in deep.most_common(top): print('%6.0fM self %5.0fM %s %s %s :: %s'%(n*T/t,self_[k]*T/t,*k,' '.join(f'{a}({c*T/t:.0f})' for a,c in ex[k].most_common(4))))
