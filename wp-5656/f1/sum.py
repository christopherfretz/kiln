import sys,collections
G=collections.defaultdict(list); n=0; tot=0
for l in open(sys.argv[1]):
    if ' | ' not in l: continue
    nm,*v=[x.strip() for x in l.split('|')]; d=dict(x.split(':',1) for x in v); tot+=1
    if d['k22']==d['c22'] and d['k19']==d['c19']: continue
    n+=1; p=nm.split('/'); 
    key=(p[0]+'/'+p[1],p[4] if p[0]=='cap' else p[3],tuple(v)) if p[0]=='cap' else (p[0],p[3],tuple(v))
    G[key].append('/'.join(p[2:]) if p[0]=='cap' else f'{p[1]}/{p[2]}/{p[4]}')
for k,v in sorted(G.items()): print(k[0],k[1],' '.join(k[2]),'::',len(v),' '.join(v[:4]))
print(n,'of',tot,'rows differ from clang')
