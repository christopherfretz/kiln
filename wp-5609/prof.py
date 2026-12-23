import re,subprocess,sys,os,collections
# prof.py ccA ccB n flags.. : self-instruction diff by function (M instructions)
S=os.environ.get('SP','$T'); a,b,n=sys.argv[1:4]; fl=sys.argv[4:]
def norm(s):
    s=re.sub(r'^\s*\[\S\] *','',s).strip(); s=re.sub(r'\.llvm\.\d+$','',s)
    m=re.match(r'_ZN(.*)E$',s)
    if m:
        t=m[1]; o=[]
        while t and t[0].isdigit():
            k=re.match(r'\d+',t)[0]; o.append(t[len(k):len(k)+int(k)]); t=t[len(k)+int(k):]
        if o and re.fullmatch(r'h[0-9a-f]{16}',o[-1]): o.pop()
        s='::'.join(o)
    for x,y in(('$LT$','<'),('$GT$','>'),('$u20$',' '),('$RF$','&'),('$C$',','),('$LP$','('),('$RP$',')'),('$u7b$','{'),('$u7d$','}'),('..','::'),('_<','<')): s=s.replace(x,y)
    return re.sub(r'::h[0-9a-f]{16}','',s)
def go(cc,t):
    subprocess.run(['perf','record','-q','-e','instructions:u','-c','1000003','-o',f'{S}/{t}.data',cc]+fl,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    r=subprocess.run(['perf','report','-i',f'{S}/{t}.data','--no-children','-F','sample,sym','--stdio','-t;'],capture_output=True,text=True).stdout
    d=collections.Counter()
    for l in r.splitlines():
        x=l.strip().split(';',1)
        if len(x)==2 and x[0].strip().isdigit(): d[norm(x[1])]+=int(x[0])
    return d
A,B=go(a,'pa'),go(b,'pb'); T=sum(B.values())-sum(A.values()); print('total',sum(A.values()),sum(B.values()),'delta',T)
k=sorted(set(A)|set(B),key=lambda s:A[s]-B[s])
for s in k[:int(n)]: print('%6d ->%6d  %+5d (%4.1f%% of delta)  %s'%(A[s],B[s],B[s]-A[s],100*(B[s]-A[s])/max(T,1),s[:140]))
print(' down:')
for s in k[::-1][:8]: print('%6d ->%6d  %+5d  %s'%(A[s],B[s],B[s]-A[s],s[:140]))
