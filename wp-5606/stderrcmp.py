import sys,subprocess,re,shlex,os,collections,difflib
A,B,L=sys.argv[1:4]; X=sys.argv[4:]; R='$B/worktrees/wp-5606/'
c=collections.Counter()
for l in open(L):
    p,w,*_=l.split()
    if w!='stderr': continue
    f=R+p; t=open(f,errors='replace').read()
    std=re.search(r'^//@ std: (\S+)',t,re.M); args=[]
    for m in re.finditer(r'^//@ args: (.*)$',t,re.M): args+=shlex.split(m[1])
    o=[]
    for K in (A,B,A):
        q=subprocess.run([K,'--target=x86_64-unknown-linux-gnu','-std='+(std[1] if std else 'c++26'),*args,*X,'-S','-emit-llvm','-o','-',f],capture_output=True,cwd=os.path.dirname(f))
        s=q.stderr.decode(errors='replace').replace(K,'K').replace(os.path.dirname(K),'KDIR')
        o.append(re.sub(r'$B/worktrees/[\w-]+|$T/[\w./-]+|\b\d{4,}\b|0x[0-9a-f]+|kiln 1\.4\.0 \([0-9a-f]+\)|kiln-[ab]\b','#',s))
    d=[x for x in difflib.unified_diff(o[0].split('\n'),o[1].split('\n'),lineterm='',n=0) if x[0] in '+-' and x[:3] not in('+++','---')]
    k='same after normalizing' if not d else ('A differs from itself' if o[0]!=o[2] else 'REAL')
    c[k]+=1
    if k!='same after normalizing': print(k,p,d[:4])
print(dict(c))
