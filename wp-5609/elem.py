import json
d={}
for f in('data/early-b0.jsonl','data/b1.jsonl','data/early-b2.jsonl'):
    for l in open(f):
        r=json.loads(l)
        if r['build']=='B2b' or 'mem' not in r: continue
        for k,(c,v,_) in r['mem'].items():
            if c: d.setdefault(k,{}).setdefault(r['build'],{})[r['id']]=(c,v)
rows=[]
for k,b in d.items():
    s=[]
    for x in('B0','B1','B2'):
        q=b.get(x); 
        if not q: s.append(None); continue
        c,v=max(q.values()); s.append(round(v/c,2))
    rows.append((k,s))
print('element size changed:'); 
for k,s in rows:
    if None not in s and len(set(s))>1 and max(s)-min(s)>.3: print('  ',k,s)
print('main node rows:')
for k,s in rows:
    if k in('exprs.nodes','stmts.nodes','decls.nodes','types.nodes','attrs.nodes','decls.vars','decls.funcs','decls.records','decls.cold.begin_loc','instantiation.retained','oven.funcs','oven.sites','types.triples','lists.spans') : print('  ',k,s)
print('decl rows',[ (k,s) for k,s in rows if k.startswith('decls.') and 'cold' not in k])
print('new since B0:'); 
for k,s in rows:
    if s[0] is None: print('  ',k,s, {u.split('/',1)[1]:d[k]['B2'].get(u) for u in ('w2/libstdcxx/cxx23/syntax','w2/libcxx/cxx20/syntax')} if 'B2' in d[k] else '')
