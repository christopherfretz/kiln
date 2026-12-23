#!/usr/bin/env python3
"""cmp.py outdir... : per-variable agreement (option off vs on)"""
import sys,glob,re,collections
tot=collections.Counter(); 
def rd(f):
    r={}
    for l in open(f,errors='replace'):
        m=re.match(r'startup (\d+) (inst|ord) (Empty|Action|Undecided)(?:\("([^"]*)"\))? (\S+) (\S+) (\S+) (.*)',l)
        if m: r[int(m[1])]=(m[2],m[3],m[4],m[8])
    return r
bits=lambda s:tuple(re.findall(r'(?:startup|actions)=(\d)',s)[:2]) if s else None
for d in sys.argv[1:]:
  for f in sorted(glob.glob(d+'/*.off')):
    a,b=rd(f),rd(f[:-4]+'.on'); tot['units']+=1
    if [ (k,v[3]) for k,v in a.items()]!=[(k,v[3]) for k,v in b.items()]: print('VARSET',f,len(a),len(b),len(set(a)^set(b))); tot['varset-differs']+=1
    for k in a.keys()&b.keys():
        x,y=a[k],b[k]; key=f"{x[1]} vs option {y[1]}"; tot[key]+=1
        if x[1]!=y[1] or x[1]=='Undecided': print(f"{f.split('/')[-1][:-4]}: {x[0]} {x[1]}({x[2]}) vs option {y[1]}({y[2]}) {x[3][:150]}")
    sa,sb=open(f+'.sum').read(),open(f[:-4]+'.on.sum').read()
    ba,bb=bits(sa),bits(sb); tot[f"bits {ba} option {bb}"]+=1
    if ba!=bb: print('BITS',f,ba,bb)
print(dict(tot))
