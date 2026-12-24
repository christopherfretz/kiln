"""bit.py <out dir> <set>: attributed block-scope / friend redeclarations per unit; units as in count.py"""
import sys,re,os
src=open('PROBES/count.py').read()
D,S=sys.argv[1:3]
head=src[:src.index('T=collections.Counter()')].replace("emit_count'","emit_block'")
exec(head)
T=collections.Counter(); ex_=collections.defaultdict(set); tot=collections.Counter()
with cf.ThreadPoolExecutor(2) as ex:
    for n,r,e in ex.map(one,U):
        if r is None or r.returncode: print(f'{n}\tMISSING rc={r and r.returncode} {e}',flush=True); continue
        rows=[l.split('\t')[1:] for l in r.stdout.splitlines() if l.startswith('bit\t')]
        tpl={(x[2],x[6],x[7]) for x in rows if x[3]=='templated'}
        g=lambda k:int(re.search(rf'^{k}\t(\d+)',r.stdout,re.M)[1])
        tot['units']+=1; tot['block-scope redeclarations']+=g('blocks'); tot['friends']+=g('friends'); tot['units with errors']+=g('errors')>0
        ent=set()
        for x in rows:
            w=x[3]
            if w=='instantiated': w='copied by instantiation' if (x[2],x[6],x[7]) in tpl else 'instantiated, no templated twin'
            T[(x[4],w,x[1],x[2],x[0],x[5]=='others=0',x[9],x[10])]+=1; ent.add(x[8]); ex_[(x[4],w,x[1],x[2],x[0],x[5]=='others=0',x[9],x[10])].add(f'{x[6]} {x[7]}')
        tot['unit x entity with the bit']+=len(ent); tot['units with the bit']+=bool(ent); re_=[x for x in rows if x[5]!='others=0']; tot['unit x entity, real redeclaration']+=len({x[8] for x in re_}); tot['same, not a friend with its own body']+=len({x[8] for x in re_ if x[9]=='no-body'})
        print(f'{n}\terrors={g("errors")}\trows={len(rows)}\tentities={len(ent)}',flush=True)
print('---- totals'); [print(f'{v}\t{k}') for k,v in tot.items()]
for k,v in sorted(T.items()): print(v,len(ex_[k]),*k[:5],'only declaration' if k[5] else 'has others',*k[6:],sorted(ex_[k])[:3],sep='\t')
