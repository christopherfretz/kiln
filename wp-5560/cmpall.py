import sys,re,collections,os
k=sys.argv[1]; O='$B/wp-5560-probes/corpus/'
idx=lambda w,t:{l.split('\t')[1]:l.strip().split('\t')+[t] for l in open(f'{O}{w}{t}-{k}/index.tsv')}
ia,ib=[{**idx(w,''),**idx(w,'3')} for w in('main','new')]; assert ia.keys()==ib.keys()

print('files',len(ia),'rc',collections.Counter(v[2] for v in ia.values()))
C=collections.Counter(); F=collections.defaultdict(set); ex=[]
norm=lambda b: re.sub(rb'/\S*/(kiln(\+\+)?)',b'K',re.sub(rb'kiln version [^\n]*',b'',b))
for f in ia:
    n=ia[f][0]
    n=ia[f][0]
    if ia[f][2]!=ib[f][2]: C['rc differs']+=1; ex.append((f,ia[f][2],ib[f][2])); continue
    if 'TIMEOUT' in (ia[f][2],ib[f][2]): C['timeout']+=1; continue
    ea,eb=[norm(open(f'{O}{w}{ia[f][3]}-{k}/{n}.err','rb').read()) for w in('main','new')]
    if ea!=eb: C['stderr differs']+=1; ex.append((f,'stderr'))
    A,B=[open(f'{O}{w}{ia[f][3]}-{k}/{n}.dump',errors='replace').read().splitlines() for w in('main','new')]
    if A==B: C['equal']+=1; continue
    ca=collections.Counter(A); cb=collections.Counter(x.replace(' op=^^','') for x in B); cr=collections.Counter(B)
    C['mark only']+=sum(((ca&cb)-(ca&cr)).values())
    rem=list((ca-cb).elements()); add=list((cb-ca).elements())
    ix=collections.defaultdict(list); K=lambda x: re.split(r' (?:in|rows|unaccounted|place|cert)=',x,maxsplit=1)[0]
    for a in add: ix[K(a)].append(a)
    gone=collections.Counter()
    for x in rem:
        if 'spec-miss' in x: C['spec-miss gone']+=1; F['spec-miss gone'].add(f); continue
        y=ix[K(x)]
        if y: y=[y.pop()]; gone[y[0]]+=1; t='in=' if ' in=' in x else 'keys'; C['changed '+t]+=1; F['changed '+t].add(f); ex.append((f,x[:220],y[0][:220])); continue
        C['REMOVED']+=1; ex.append((f,x[:220]))
    for a in (collections.Counter(add)-gone).elements(): C['added '+((a.split()+['?','?'])[1])]+=1; F['added'].add(f)
print(dict(C)); print({x:len(y) for x,y in F.items()})
for e in ex[:40]: print(e)
