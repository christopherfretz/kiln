#!/usr/bin/env python3
# cmp.py base.dump new.dump ...pairs: multiset line diff, classified. -v prints lines
import sys,re,collections
from scan import scan
v='-v' in sys.argv; A=[a for a in sys.argv[1:] if a not in('-v','-f')]
tot=collections.Counter()
for b,n in zip(A[::2],A[1::2]):
    try: B=open(b,errors='replace').read(); N=open(n,errors='replace').read()
    except FileNotFoundError: print('MISSING',b,n); continue
    if B==N: tot['same']+=1; continue
    tot['changed files']+=1
    cb,cn=collections.Counter(B.split('\n')),collections.Counter(N.split('\n'))
    gone,new=cb-cn,cn-cb
    kb,kn=scan(b),scan(n); c=collections.Counter()
    for k in set(kb)|set(kn):
        if k not in kb: c['key added']+=1; continue
        if k not in kn: c['key gone']+=1; continue
        x,y=kb[k],kn[k]
        if x==y: continue
        f='failed' in x['head'] or 'unsatisfied' in x['head']; t='failed' if f else 'SUCCESSFUL'
        c[f'{t} key changed']+=1
        if x['root']!=y['root']: c[f'{t} root changed']+=1
        if x['head']!=y['head']: c[f'{t} head changed']+=1
        if 'cert=0' in x['head'] and 'cert=1' in y['head']: c['cert 0->1']+=1
        if 'cert=1' in x['head'] and 'cert=0' in y['head']: c['cert 1->0']+=1
        if x['fail']!=y['fail']: c['fail changed']+=1
    for l,m in gone.items():
        c['spec-miss gone' if l.startswith('spec-miss') else 'keys line gone' if l.startswith('keys') else 'row gone']+=m
    for l,m in new.items():
        c['spec-miss new' if l.startswith('spec-miss') else 'keys line new' if l.startswith('keys') else 'row new']+=m
    tot.update(c)
    if v or '-f' in sys.argv: print('##',n,dict(c))
    if v:
        for l in gone: print('  -',l[:260])
        for l in new: print('  +',l[:260])
print(dict(tot))
