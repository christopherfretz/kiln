import json,subprocess
D={};M={}
for l in open('data/bis.jsonl'):
    r=json.loads(l); D.setdefault(r['id'],{})[r['build']]=min(x['ins'] for x in r['runs'])/1e6
fp=[l.split()[0] for l in open('fp-list.txt')]
def pos(b): return 0 if b=='B0' else 0.5 if b=='B1' else 1e9 if b=='B2' else next((i+1 for i,h in enumerate(fp) if b.startswith(h) or h.startswith(b[:9])),-1)
bs=sorted({b for v in D.values() for b in v},key=pos); print([(b,pos(b)) for b in bs])
for i,v in D.items(): print(f"{i:44}",' '.join(f"{v.get(b,0):9.0f}" for b in bs), ' | steps % of B1:',' '.join(f"{100*(v[y]-v[x])/v['B1']:+.1f}" for x,y in zip(bs,bs[1:]) if x in v and y in v))
