# irsweep.py <A kiln++> <B kiln++> <outfile> [extra flags]: exit code, stderr and IR of A and B on every corpus file (its own std/args) and header units
import resource,sys,subprocess,glob,re,shlex,concurrent.futures as cf,os
A,B,OUT=sys.argv[1:4]; X=sys.argv[4:]
R='$B/worktrees/wp-5606/'
fs=sorted(f for f in glob.glob(R+'tests/codegen/**/*.cpp',recursive=True)+glob.glob(R+'tests/conformance/**/*.cpp',recursive=True) if '/Inputs/' not in f)
def lim(): resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.nice(15)
def one(f):
    t=open(f,errors='replace').read()
    std=re.search(r'^//@ std: (\S+)',t,re.M); args=[]
    for m in re.finditer(r'^//@ args: (.*)$',t,re.M):
        try: args+=shlex.split(m[1])
        except ValueError: pass
    r=[]
    for K in (A,B):
        try:
            p=subprocess.run([K,'--target=x86_64-unknown-linux-gnu','-std='+(std[1] if std else 'c++26'),*args,*X,'-S','-emit-llvm','-o','-',f],capture_output=True,cwd=os.path.dirname(f),timeout=120,preexec_fn=lim)
            r.append((p.returncode,p.stdout,p.stderr.replace(K.encode(),b'K')))
        except subprocess.TimeoutExpired: r.append(('timeout',b'',b''))
    return f,r
n=ok=0; o=open(OUT,'w')
with cf.ThreadPoolExecutor(4) as ex:
    for f,(a,b) in ex.map(one,fs):
        bad=[x[0] for x in (a,b) if x[0]=='timeout' or x[0]<0 or x[0]>1]
        if bad: print(f[len(R):],'ABNORMAL',a[0],b[0],a[2][-150:],b[2][-150:],file=sys.stderr)
        n+=1; ok+=a[0]==0
        d=[w for w,i in (('rc',0),('ir',1),('stderr',2)) if a[i]!=b[i]]
        if d: print(f[len(R):],','.join(d),a[0],b[0],file=o)
o.close(); print(n,'files',ok,'compile with A;',sum(1 for _ in open(OUT)),'differ')
