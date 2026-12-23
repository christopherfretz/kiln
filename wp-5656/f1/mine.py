# rows of `typeid` that differ from clang while the twin without `typeid` agrees with clang
import sys
R={}
for l in open(sys.argv[1]):
    if ' | ' not in l: continue
    nm,*v=[x.strip() for x in l.split('|')]; R[nm]=dict(x.split(':',1) for x in v)
b=lambda d:d['k22']!=d['c22'] or d['k19']!=d['c19']
n=m=0
for nm,d in R.items():
    if '/typeid' in nm and b(d):
        t=R.get(nm.replace('typeid_g','plain').replace('/typeid','/plain'))
        n+=1
        if t and not b(t): m+=1; print(nm,d,'| plain', t['c22'],t['k22'])
print(n,'typeid rows differ;',m,'with an agreeing plain twin')
