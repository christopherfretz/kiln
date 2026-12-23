import re,collections,sys,difflib
O='$B/wp-5560-probes/corpus/'; k=sys.argv[1]
idx=lambda w,t:{l.split('\t')[1]:l.strip().split('\t')+[t] for l in open(f'{O}{w}{t}-{k}/index.tsv')}
ia,ib=[{**idx(w,''),**idx(w,'3')} for w in('main','new')]
norm=lambda b: re.sub(rb'/\S*/(kiln(\+\+)?)',b'K',re.sub(rb'kiln version [^\n]*',b'',b))
n=0;c=collections.Counter()
for f in ia:
    a,b=[norm(open(f'{O}{w}{i[f][3]}-{k}/{i[f][0]}.err','rb').read()) for w,i in(('main',ia),('new',ib))]
    if a!=b:
        n+=1; d=[l for l in difflib.unified_diff(a.decode(errors='replace').split('\n'),b.decode(errors='replace').split('\n'),lineterm='',n=0) if l[:3] not in('---','+++','@@ ') and l[0] in '+-']
        g=tuple(re.sub(r'\d+|[0-9a-f]{6,}','#',l)[:150] for l in d[:4]); c[g]+=1
        if c[g]==1: print(f,ia[f][3],len(d)); print('\n'.join('   '+l[:230] for l in d[:6]))
print(n,'groups',sorted(c.values(),reverse=True))
