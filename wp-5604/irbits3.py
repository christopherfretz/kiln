#!/usr/bin/env python3
"""irbits.py : the two bits of each unit against clang's -O0 IR; UNSAFE = a bit false where the IR has it true"""
import re,collections,os
def summ(p): 
    s=open(p).read(); return tuple(map(int,re.findall(r'(?:startup|actions)=(\d)',s)[:2])) if 'startup-summary i' in s else None
for name,ir,d in (('probes','ir.probes.txt','out3/probes'),('support142','ir.support142.txt','out/support142'),('more','ir.more.txt','out/more'),('allstd','ir.allstd.txt','out/allstd')):
    c=collections.Counter()
    for l in open(ir):
        m=re.match(r'(\S+) (\d+) total=(\d+) inst=(\d+)',l)
        if not m: c['clang-rc']+=1; continue
        p=f'{d}/{m[1]}.off.sum'
        if not os.path.exists(p): c['missing']+=1; continue
        b=summ(p); i=(int(int(m[4])>0),int(int(m[3])>1))
        c[m[2],'bits',b,'ir',i]+=1
        if b is None or b!=i: print('  UNSAFE' if b is None or b[0]<i[0] or b[1]<i[1] else '  extra ',m[1],m[2],b,i,l.strip().split('|')[1][:200])
    print(name); [print('  ',k,v) for k,v in sorted(c.items(),key=str)]
