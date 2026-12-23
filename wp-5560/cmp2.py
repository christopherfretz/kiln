import sys,re,collections
k=sys.argv[1]; O='$B/wp-5560-probes/corpus/'
idx=lambda w:{l.split('\t')[1]:l.strip().split('\t') for l in open(f'{O}{w}-{k}/index.tsv')}
ia,ib=idx('main'),idx('new')
C=collections.Counter(); F=collections.defaultdict(set); inrows=[]; other=[]; added=collections.Counter(); marked=0
noin=lambda x:re.sub(r' in=\S+(?: at \S+)?|routes=\S+','',x)
for f in ia:
    r=lambda w:open(f'{O}{w}-{k}/{ia[f][0]}.dump',errors='replace').read().splitlines()
    A,B=r('main'),r('new')
    if A==B: continue
    marked+=sum(' op=^^' in x for x in B)
    ca=collections.Counter(A); cb=collections.Counter(x.replace(' op=^^','') for x in B)
    cbraw=collections.Counter(B)
    rem=list((ca-cb).elements()); add=list((cb-ca).elements())
    C['mark-only on existing row']+=sum(((ca&cb)-(ca&cbraw)).values()); 
    for x in rem:
        if 'spec-miss' in x: C['spec-miss gone']+=1; F['spec-miss gone'].add(f); continue
        y=[a for a in add if re.sub(r' in=.*','',a)==re.sub(r' in=.*','',x)]
        if y and ' in=' in x:
            C['in= changed']+=1; F['in= changed'].add(f); inrows.append((f,x,y[0])); add.remove(y[0]); continue
        C['OTHER']+=1; other.append((f,x))
    for a in add: added[(a.split() or ['?'])[1] if len(a.split())>1 else a]+=1; F['added'].add(f)
print('files',len(ia),'changed',sum(1 for _ in F['added']),dict(C),'marked rows',marked)
print('added by role',added.most_common(20)); print({x:len(y) for x,y in F.items()})
for x in other[:60]: print('OTHER',x)
open(f'{O}in-{k}.txt','w').write('\n'.join(f'{f}\n  - {a}\n  + {b}' for f,a,b in inrows))
