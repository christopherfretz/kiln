# respages.py kiln flags...: resident pages of the executable near the end of the run, by symbol module
import sys,os,subprocess,time,struct,re,bisect
from collections import Counter
b=os.path.realpath(sys.argv[1]); p=subprocess.Popen([b.replace('/kiln','/kiln++')]+sys.argv[2:],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); best=None
while p.poll() is None:
    try:
        maps=[l.split() for l in open(f'/proc/{p.pid}/maps')]; pm=open(f'/proc/{p.pid}/pagemap','rb'); cur=[]
        for m in maps:
            if len(m)>5 and m[5].endswith('/kiln'):
                lo,hi=(int(x,16) for x in m[0].split('-')); off=int(m[2],16); pm.seek(lo//4096*8); d=pm.read((hi-lo)//4096*8)
                for i in range(len(d)//8):
                    v=struct.unpack_from('<Q',d,i*8)[0]
                    if v>>63: cur.append((m[1],off+i*4096))
        if cur: best=cur
    except (OSError,ValueError): pass
    time.sleep(0.02)
seg=[]
for l in subprocess.run(['llvm-readelf-22','-lW',b],capture_output=True,text=True).stdout.splitlines():
    x=l.split()
    if x and x[0]=='LOAD': seg.append((int(x[1],16),int(x[2],16),int(x[4],16)))
sy=[]
for l in subprocess.run(['llvm-nm-22','-S','--defined-only','--demangle','-n',b],capture_output=True,text=True).stdout.splitlines():
    x=l.split(None,3)
    if len(x)==4 and x[2] in 'tTwW': sy.append((int(x[0],16),int(x[1],16),x[3]))
A=[s[0] for s in sy]; C=Counter(); T=Counter(k for k,_ in best)
for perm,o in best:
    if 'x' not in perm: continue
    va=next((o-so+v for so,v,fs in seg if so<=o<so+fs),None)
    if va is None: continue
    i=max(0,bisect.bisect_right(A,va)-1)
    while i<len(sy) and sy[i][0]<va+4096:
        n=min(sy[i][0]+sy[i][1],va+4096)-max(sy[i][0],va)
        if n>0:
            m=re.search(r'\b(kiln_\w+)(?:\.\.|::)(\w+)',sy[i][2]); C[m[1]+'::'+m[2] if m else 'other']+=n
        i+=1
print('resident pages (KB):',{k:v*4 for k,v in T.items()})
rec=re.compile(r'written|record|extent|spec_ref|odr_uses|decl_order|dump|discard_marks|lookup_marks|provenance|fn_names')
print('text KB',sum(C.values())//1024,'in record modules',sum(v for k,v in C.items() if rec.search(k))//1024)
print([(k,v//1024) for k,v in C.most_common(24)])
