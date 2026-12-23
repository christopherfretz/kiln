#!/usr/bin/env python3
"""calib.py KILN list...: TEMP5604 rows per unit; prints the largest per evaluation and per unit"""
import sys,shlex,subprocess,re,os,concurrent.futures as cf
k=sys.argv[1]; U=[]
for l in sys.argv[2:]:
    for x in open(l):
        n,a=x.rstrip('\n').split('\t'); U.append((n,shlex.split(a)))
U=list({(n,tuple(a)):0 for n,a in U})
def go(u):
    e=dict(os.environ); e.pop('MAKEFLAGS',None); e['TEMP5604']='1'
    p=subprocess.run([k,'-fkiln-dump-startup-summary',*u[1]],env=e,capture_output=True,text=True,errors='replace')
    rows=[dict((a,b) for a,b in re.findall(r'(\w+)=(\w+)',l)) for l in p.stderr.splitlines() if l.startswith('T5604')]
    s=[l for l in p.stdout.splitlines() if l.startswith('startup-summary')]
    return u[0],p.returncode,rows,s[0] if s else 'NOLINE'
with cf.ThreadPoolExecutor(int(os.environ.get('NP','4'))) as ex: R=list(ex.map(go,U))
print('units',len(R),'rc!=0',[r[0] for r in R if r[1]])
for f in('steps','bytes','made','size'):
    x=sorted(((int(w[f]),r[0]) for r in R for w in r[2]),reverse=True)[:6]; print(f,x)
x=sorted(((max([int(w['work']) for w in r[2]] or [0]),len(r[2]),r[0]) for r in R),reverse=True)[:8]; print('unit work',x)
F=lambda s,f:int(re.search(rf'\b{f}=(\d+)',s)[1]) if s!='NOLINE' else -1
for f in('undecided','undecided_by_cap','instantiated_startup','two_startup_actions'):
    print(f,sum(F(r[3],f)>0 for r in R),[r[0] for r in R if F(r[3],f)>0][:20])
print('noline',[r[0] for r in R if r[3]=='NOLINE'])
