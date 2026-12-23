import re,subprocess,sys,os,pickle
# incl.py outprefix period cc flags..: call stacks (ASLR off, no perf inlining), symbolized with llvm-symbolizer (inlined frames,
# file:line). <out>.stk: one stack per line, leaf first, 'func@file:line' joined by ';'
out,per,cc=sys.argv[1:4]; fl=sys.argv[4:]
S=os.environ['SP']; dat=f'{S}/{os.path.basename(out)}.cg'; exe=os.path.realpath(cc)
subprocess.run(['flock',S+'/perf.lock','perf','record','-q','-e','instructions:u','-c',per,'--call-graph','dwarf,32768','-o',dat,cc]+fl,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
t=subprocess.run(['perf','script','--no-inline','-i',dat,'-F','ip,sym,dso'],capture_output=True,text=True).stdout
mm=subprocess.run(['perf','script','--show-mmap-events','-i',dat,'-F','comm'],capture_output=True,text=True).stdout
b=[(int(m[1],16),int(m[2],16)) for m in re.finditer(r'\[0x([0-9a-f]+)\(0x[0-9a-f]+\) @ (0x[0-9a-f]+|0) .*r-xp '+re.escape(exe)+r'$',mm,re.M)]
seg=[l.split() for l in subprocess.run(['readelf','-lW',exe],capture_output=True,text=True).stdout.splitlines() if ' R E ' in l][0]
# text mapped at start for page offset pgoff: vaddr = file off + (p_vaddr - p_offset)
BASE=b[0][0]-(b[0][1]+int(seg[2],16)-int(seg[1],16))
os.unlink(dat)
st=[[l.strip() for l in b.split('\n') if l.strip()] for b in t.split('\n\n') if b.strip()]
ad=set(); P=[]
for s in st:
    q=[]
    for i,l in enumerate(s):
        m=re.match(r'([0-9a-f]+) (.*) \((.*)\)$',l)
        if not m: continue
        ip=int(m[1],16)
        if m[3].startswith(exe): a=ip-BASE-(1 if i else 0); ad.add(a); q.append(a)
        else: q.append(m[2].split('+')[0]+'@')
    P.append(q)
ad=sorted(ad)
r=subprocess.run(['llvm-symbolizer-22','--obj='+exe,'--output-style=JSON','--functions=linkage'],input='\n'.join(hex(a) for a in ad)+'\n',capture_output=True,text=True).stdout
import json
def nm(s):
    m=re.match(r'_ZN(.*)',s)
    if m:
        t=m[1]; o=[]
        while t and t[0].isdigit():
            k=re.match(r'\d+',t)[0]; o.append(t[len(k):len(k)+int(k)]); t=t[len(k)+int(k):]
        if o and re.fullmatch(r'h[0-9a-f]{16}',o[-1]): o.pop()
        s='::'.join(o)
    s=re.sub(r'(::h[0-9a-f]{16})?( ?\(?\.llvm\.\d+\)?)?$','',s)
    return s.replace(';',',').replace('@','')
sym={}
for a,l in zip(ad,r.splitlines()):
    j=json.loads(l); sym[a]=[f"{nm(f['FunctionName'])}@{re.sub('.*/crates/','',f['FileName'])}:{f['Line']}" for f in j.get('Symbol',[])]
with open(out+'.stk','w') as f:
    for q in P: f.write(';'.join(x for a in q for x in (sym[a] if isinstance(a,int) else [a]))+'\n')
print(out,len(P),'addrs',len(ad))
